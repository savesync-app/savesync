//! Canonical paths ⇄ local files.
//!
//! A canonical pattern looks like `<winAppData>/Hades/**`. The first component is a
//! root token that every device maps to its own folder (native Windows, a Proton
//! prefix, an emulator's NAND, …). Collecting a source turns its patterns into a
//! list of [`LocalFile`]s with canonical paths, so the same save gets the same path
//! everywhere.

use anyhow::{bail, Result};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

pub type RootMap = BTreeMap<String, PathBuf>;

/// Upper bounds that keep a bad pattern from walking a whole drive.
pub const MAX_FILES_PER_SOURCE: usize = 50_000;
pub const MAX_BYTES_PER_SOURCE: u64 = 16 * 1024 * 1024 * 1024;

pub const TEMP_SUFFIX: &str = ".savesync-tmp";
const JUNK: &[&str] = &["desktop.ini", "thumbs.db", ".ds_store"];

#[derive(Debug, Clone)]
pub struct LocalFile {
    pub canonical: String,
    pub abs: PathBuf,
    pub size: u64,
    pub mtime: i64,
}

pub fn has_glob(s: &str) -> bool {
    s.contains(['*', '?', '[', '{'])
}

/// `<winAppData>/Hades/**` → (`<winAppData>`, `Hades/**`)
pub fn split_token(pattern: &str) -> Option<(&str, &str)> {
    if !pattern.starts_with('<') {
        return None;
    }
    let end = pattern.find('>')?;
    let token = &pattern[..=end];
    let rest = pattern[end + 1..].trim_start_matches('/');
    Some((token, rest))
}

pub fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn rel_string(path: &Path) -> String {
    let mut out = String::new();
    for c in path.components() {
        if let Component::Normal(s) = c {
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(&s.to_string_lossy());
        }
    }
    out
}

fn build_glob(pattern: &str, ci: bool) -> Result<globset::Glob> {
    Ok(GlobBuilder::new(pattern).case_insensitive(ci).literal_separator(true).backslash_escape(false).build()?)
}

/// Decides whether a canonical path belongs to a source (its "projection").
#[derive(Clone)]
pub struct Matcher {
    set: GlobSet,
}

impl Matcher {
    pub fn new(patterns: &[String], ci: bool) -> Result<Self> {
        let mut b = GlobSetBuilder::new();
        for p in patterns {
            b.add(build_glob(p, ci)?);
            b.add(build_glob(&format!("{}/**", p.trim_end_matches('/')), ci)?);
        }
        Ok(Matcher { set: b.build()? })
    }
    pub fn is_match(&self, canonical: &str) -> bool {
        self.set.is_match(canonical)
    }
}

/// Resolves path components case-insensitively (Wine prefixes on Linux) with a
/// directory-listing cache, which makes probing thousands of Ludusavi paths cheap.
pub struct CiResolver {
    ci: bool,
    cache: HashMap<PathBuf, Option<Vec<String>>>,
}

impl CiResolver {
    pub fn new(ci: bool) -> Self {
        CiResolver { ci, cache: HashMap::new() }
    }

    fn children(&mut self, dir: &Path) -> Option<&Vec<String>> {
        self.cache
            .entry(dir.to_path_buf())
            .or_insert_with(|| {
                std::fs::read_dir(dir)
                    .ok()
                    .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            })
            .as_ref()
    }

    fn step(&mut self, cur: &Path, comp: &str) -> Option<PathBuf> {
        if !self.ci {
            let p = cur.join(comp);
            return p.symlink_metadata().is_ok().then_some(p);
        }
        let children = self.children(cur)?;
        if children.iter().any(|c| c == comp) {
            return Some(cur.join(comp));
        }
        let lower = comp.to_lowercase();
        children.iter().find(|c| c.to_lowercase() == lower).map(|c| cur.join(c))
    }

    /// Resolves an existing path or returns `None`.
    pub fn resolve(&mut self, base: &Path, comps: &[&str]) -> Option<PathBuf> {
        let mut cur = base.to_path_buf();
        for comp in comps {
            match *comp {
                "" | "." => continue,
                ".." => return None,
                c => cur = self.step(&cur, c)?,
            }
        }
        Some(cur)
    }

    /// Resolves as far as the path exists, then appends the rest verbatim.
    pub fn resolve_for_write(&mut self, base: &Path, comps: &[&str]) -> Option<PathBuf> {
        let mut cur = base.to_path_buf();
        let mut exists = true;
        for comp in comps {
            match *comp {
                "" | "." => continue,
                ".." => return None,
                c => {
                    if exists {
                        if let Some(next) = self.step(&cur, c) {
                            cur = next;
                            continue;
                        }
                        exists = false;
                    }
                    cur.push(c);
                }
            }
        }
        Some(cur)
    }
}

/// Maps a canonical path to the local file it should be written to.
pub fn to_local(roots: &RootMap, canonical: &str, resolver: &mut CiResolver) -> Option<PathBuf> {
    let (token, rest) = split_token(canonical)?;
    let base = roots.get(token)?;
    let comps: Vec<&str> = rest.split('/').collect();
    resolver.resolve_for_write(base, &comps)
}

/// Finds all files of a source.
pub fn collect(roots: &RootMap, patterns: &[String], ci: bool) -> Result<Vec<LocalFile>> {
    collect_with(&mut CiResolver::new(ci), roots, patterns)
}

/// Same as [`collect`] but reuses a resolver (and its directory cache) across many probes.
pub fn collect_with(resolver: &mut CiResolver, roots: &RootMap, patterns: &[String]) -> Result<Vec<LocalFile>> {
    let ci = resolver.ci;
    let mut out: BTreeMap<String, LocalFile> = BTreeMap::new();
    let mut total: u64 = 0;

    let mut add = |out: &mut BTreeMap<String, LocalFile>, token: &str, base: &Path, path: &Path| -> Result<()> {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if name.ends_with(TEMP_SUFFIX) || JUNK.contains(&name.as_str()) {
            return Ok(());
        }
        let Ok(meta) = std::fs::metadata(path) else { return Ok(()) };
        if !meta.is_file() {
            return Ok(());
        }
        let Ok(rel) = path.strip_prefix(base) else { return Ok(()) };
        let canonical = format!("{}/{}", token, rel_string(rel));
        if out.contains_key(&canonical) {
            return Ok(());
        }
        total += meta.len();
        if out.len() >= MAX_FILES_PER_SOURCE || total > MAX_BYTES_PER_SOURCE {
            bail!("save folder is unexpectedly large (>{} files or >16 GiB), skipping it", MAX_FILES_PER_SOURCE);
        }
        out.insert(canonical.clone(), LocalFile { canonical, abs: path.to_path_buf(), size: meta.len(), mtime: mtime_ms(&meta) });
        Ok(())
    };

    for pat in patterns {
        let Some((token, rest)) = split_token(pat) else { continue };
        let Some(base) = roots.get(token) else { continue };
        if !base.is_dir() {
            continue;
        }
        let comps: Vec<&str> = rest.split('/').filter(|c| !c.is_empty()).collect();
        let static_len = comps.iter().take_while(|c| !has_glob(c)).count();
        let Some(start) = resolver.resolve(base, &comps[..static_len]) else { continue };

        if static_len == comps.len() {
            // A plain path: either one file or a whole folder.
            if start.is_file() {
                add(&mut out, token, base, &start)?;
            } else if start.is_dir() {
                for entry in walkdir::WalkDir::new(&start).follow_links(false).max_depth(64).into_iter().filter_map(|e| e.ok()) {
                    if entry.file_type().is_file() {
                        add(&mut out, token, base, entry.path())?;
                    }
                }
            }
            continue;
        }

        let mut gs = GlobSetBuilder::new();
        gs.add(build_glob(rest, ci)?);
        gs.add(build_glob(&format!("{}/**", rest.trim_end_matches('/')), ci)?);
        let glob = gs.build()?;
        let remaining = &comps[static_len..];
        let bounded = !remaining.iter().any(|c| c.contains("**"));
        // Bounded patterns may still match a directory, whose content we want too.
        let max_depth = if bounded { remaining.len() + 32 } else { 64 };
        let mut walker = walkdir::WalkDir::new(&start).follow_links(false).max_depth(max_depth).into_iter();
        while let Some(entry) = walker.next() {
            let Ok(entry) = entry else { continue };
            let Ok(rel) = entry.path().strip_prefix(base) else { continue };
            let rel = rel_string(rel);
            if entry.file_type().is_dir() {
                // Prune directories deeper than the pattern that did not match anything above.
                let depth = entry.depth();
                if bounded && depth >= remaining.len() && !glob.is_match(&rel) && !ancestor_matches(&glob, &rel) {
                    walker.skip_current_dir();
                }
                continue;
            }
            if entry.file_type().is_file() && glob.is_match(&rel) {
                add(&mut out, token, base, entry.path())?;
            }
        }
    }
    Ok(out.into_values().collect())
}

fn ancestor_matches(glob: &GlobSet, rel: &str) -> bool {
    let mut cur = rel;
    while let Some(i) = cur.rfind('/') {
        cur = &cur[..i];
        if glob.is_match(cur) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("savesync-test-{}", rand_suffix()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn rand_suffix() -> String {
        format!("{}-{}", std::process::id(), crate::now_ms() % 1_000_000 + COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
    }
    static COUNTER: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

    #[test]
    fn collects_dirs_files_and_globs() {
        let base = tmp();
        std::fs::create_dir_all(base.join("Hades/Profiles")).unwrap();
        std::fs::write(base.join("Hades/Profile1.sav"), b"a").unwrap();
        std::fs::write(base.join("Hades/Profiles/p.sav"), b"b").unwrap();
        std::fs::write(base.join("Hades/desktop.ini"), b"x").unwrap();
        std::fs::create_dir_all(base.join("Other/u123/save")).unwrap();
        std::fs::write(base.join("Other/u123/save/slot.dat"), b"c").unwrap();
        std::fs::write(base.join("Other/u123/notes.txt"), b"d").unwrap();

        let mut roots = RootMap::new();
        roots.insert("<winAppData>".into(), base.clone());
        let files = collect(&roots, &["<winAppData>/hades".into(), "<winAppData>/Other/*/save".into()], true).unwrap();
        let names: Vec<_> = files.iter().map(|f| f.canonical.as_str()).collect();
        assert_eq!(
            names,
            vec!["<winAppData>/Hades/Profile1.sav", "<winAppData>/Hades/Profiles/p.sav", "<winAppData>/Other/u123/save/slot.dat"]
        );

        let m = Matcher::new(&["<winAppData>/hades".into()], true).unwrap();
        assert!(m.is_match("<winAppData>/Hades/Profile1.sav"));
        assert!(!m.is_match("<winAppData>/Other/u123/save/slot.dat"));

        let mut r = CiResolver::new(true);
        let p = to_local(&roots, "<winAppData>/HADES/new/file.sav", &mut r).unwrap();
        assert_eq!(p, base.join("Hades/new/file.sav"));
        std::fs::remove_dir_all(base).ok();
    }
}
