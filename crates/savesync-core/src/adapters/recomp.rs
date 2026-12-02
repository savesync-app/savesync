//! Recompiled ports (the RecompLauncher catalogue): table driven, see `recomps.toml`.

use super::{native_roots, source_id, DetectedSource, ScanContext};
use crate::fsglob::{self, RootMap};
use crate::model::{Game, GameIdentity, SyncMode};
use crate::names::title_key;
use serde::Deserialize;
use std::path::{Path, PathBuf};

const BUILTIN: &str = include_str!("recomps.toml");

#[derive(Debug, Clone, Deserialize)]
pub struct RecompDef {
    pub id: String,
    pub name: String,
    pub title: String,
    pub system: String,
    pub paths: Vec<String>,
    #[serde(default)]
    pub patterns: Vec<String>,
    /// N64 recomps: the save file's name without `.bin` (the game id, e.g. `mm.n64.us.1.0`). With
    /// it, SaveSync converts the save to and from emulators such as RetroArch.
    #[serde(default)]
    pub save_file: Option<String>,
    /// N64 recomps: `eeprom4k`, `eeprom16k`, `sram` or `flash`.
    #[serde(default)]
    pub save_type: Option<String>,
}

impl RecompDef {
    fn format(&self) -> Option<crate::convert::SaveFormat> {
        let file = self.save_file.clone().filter(|f| !f.is_empty() && !f.contains(['/', '\\']))?;
        (self.system == "n64").then(|| crate::convert::SaveFormat::N64Recomp {
            file,
            kind: self.save_type.as_deref().and_then(crate::convert::N64Kind::parse),
        })
    }
}

#[derive(Deserialize)]
struct RecompFile {
    #[serde(default)]
    recomp: Vec<RecompDef>,
}

/// Built-in definitions merged with the user's `recomps.toml`.
pub fn definitions() -> Vec<RecompDef> {
    let mut defs = toml::from_str::<RecompFile>(BUILTIN).map(|f| f.recomp).unwrap_or_default();
    let user_file = crate::config::AppPaths::detect().config_file.with_file_name("recomps.toml");
    if let Ok(text) = std::fs::read_to_string(&user_file) {
        match toml::from_str::<RecompFile>(&text) {
            Ok(f) => {
                for d in f.recomp {
                    defs.retain(|x| x.id != d.id);
                    defs.push(d);
                }
            }
            Err(e) => tracing::warn!("ignoring {}: {e}", user_file.display()),
        }
    }
    defs
}

/// Expands a path template into existing directories (`*` matches one folder level).
fn expand(template: &str, roots: &RootMap, must_exist: bool) -> Vec<PathBuf> {
    let Some((token, rest)) = fsglob::split_token(template) else { return Vec::new() };
    let Some(base) = roots.get(token) else { return Vec::new() };
    let mut current = vec![base.clone()];
    let comps: Vec<&str> = rest.split('/').filter(|c| !c.is_empty()).collect();
    for (i, comp) in comps.iter().enumerate() {
        let last = i + 1 == comps.len();
        let mut next = Vec::new();
        for dir in current {
            if *comp == "*" {
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    next.extend(rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()));
                }
            } else {
                let p = dir.join(comp);
                if p.is_dir() || (last && !must_exist) {
                    next.push(p);
                }
            }
        }
        current = next;
    }
    current
}

fn identity(def: &RecompDef) -> GameIdentity {
    GameIdentity {
        keys: vec![format!("recomp:{}", def.id), title_key(&def.system, &def.title)],
        title: def.title.clone(),
        system: def.system.clone(),
        steam_appid: None,
        title_is_guess: false,
    }
}

fn source(def: &RecompDef, dir: &Path, potential: bool) -> DetectedSource {
    let mut roots = RootMap::new();
    roots.insert("<recomp>".into(), dir.to_path_buf());
    let patterns = if def.patterns.is_empty() {
        vec!["<recomp>".to_string()]
    } else {
        def.patterns.iter().map(|p| format!("<recomp>/{}", p.trim_start_matches('/'))).collect()
    };
    DetectedSource {
        id: source_id(&["recomp", &def.id, &dir.to_string_lossy()]),
        identity: identity(def),
        kind: "recomp".into(),
        label: def.name.clone(),
        display_root: dir.display().to_string(),
        roots,
        patterns,
        case_insensitive: cfg!(windows),
        default_mode: SyncMode::Sync,
        potential,
        format: def.format(),
    }
}

/// The folders of the recomps that ran here.
pub fn installed(ctx: &ScanContext) -> Vec<PathBuf> {
    let roots = native_roots(&ctx.home);
    definitions().iter().flat_map(|d| d.paths.iter().flat_map(|t| expand(t, &roots, true)).collect::<Vec<_>>()).collect()
}

pub fn scan(ctx: &ScanContext) -> Vec<DetectedSource> {
    let roots = native_roots(&ctx.home);
    let mut out = Vec::new();
    for def in definitions() {
        for template in &def.paths {
            for dir in expand(template, &roots, true) {
                let src = source(&def, &dir, false);
                if src.collect().map(|f| !f.is_empty()).unwrap_or(false) {
                    out.push(src);
                }
            }
        }
    }
    out
}

/// The recomp was started here once (its folder exists) but has no save yet.
pub fn candidate(ctx: &ScanContext, game: &Game) -> Option<DetectedSource> {
    let roots = native_roots(&ctx.home);
    for def in definitions() {
        let id = identity(&def);
        if !id.keys.iter().any(|k| game.keys.contains(k)) {
            continue;
        }
        for template in &def.paths {
            for dir in expand(template, &roots, false) {
                if dir.parent().is_some_and(|p| p.is_dir()) {
                    return Some(source(&def, &dir, true));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn builtin_table_parses() {
        let defs = super::definitions();
        assert!(defs.iter().any(|d| d.id == "zelda64recomp"));
    }
}
