//! PC games outside of Steam: Hydra Launcher, AnkerGames, Heroic, Lutris, Bottles,
//! plain Wine and non-Steam shortcuts on the Steam Deck.
//!
//! Save locations come from the Ludusavi manifest, so this works no matter which
//! launcher installed a game. Games from repack launchers often use a Steam
//! emulator whose `remote` folder has the same layout as Steam Cloud; those map
//! to `<steamRemote>` and merge with the real Steam copy of the game.

use super::launchers::LauncherGame;
use super::{
    is_wine_prefix, ludusavi_patterns, native_os, native_roots, source_id, wine_roots, DetectedSource, PathCtx, ScanContext,
};
use crate::fsglob::{self, CiResolver, RootMap};
use crate::ludusavi::LudusaviGame;
use crate::model::{Game, GameIdentity, SyncMode};
use crate::names::{normalize_title, title_key};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Steam emulators used by repacks: (label, folder holding `<appid>/remote`).
const STEAM_EMUS: &[(&str, &str)] = &[
    ("Goldberg", "<winAppData>/Goldberg SteamEmu Saves"),
    ("GSE", "<winAppData>/GSE Saves"),
    ("CODEX", "<winPublic>/Documents/Steam/CODEX"),
    ("RUNE", "<winPublic>/Documents/Steam/RUNE"),
    ("CODEX", "<winAppData>/Steam/CODEX"),
    ("EMPRESS", "<winAppData>/EMPRESS"),
];

/// Launchers we can attribute games to: (id, label).
pub const LAUNCHERS: &[(&str, &str)] = &[("hydra", "Hydra"), ("ankergames", "AnkerGames")];

fn launcher_label(id: &str) -> &str {
    LAUNCHERS.iter().find(|(i, _)| *i == id).map(|(_, l)| *l).unwrap_or(id)
}

/// Library folders per launcher: configured ones, the ones the launchers name and a few
/// common defaults.
fn library_dirs(ctx: &ScanContext) -> Vec<(String, PathBuf)> {
    let home = &ctx.home;
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for (id, dirs) in ctx.config.library_dirs.iter().filter(|(id, _)| ctx.enabled(id)) {
        out.extend(dirs.iter().map(|d| (id.clone(), d.clone())));
    }
    out.extend(ctx.launchers.libraries.iter().map(|(id, d)| (id.to_string(), d.clone())));
    if ctx.enabled("ankergames") {
        for d in [home.join("AnkerGames"), home.join("Games/AnkerGames"), PathBuf::from("C:\\AnkerGames"), PathBuf::from("D:\\AnkerGames")] {
            out.push(("ankergames".into(), d));
        }
    }
    let mut seen = HashSet::new();
    out.retain(|(id, d)| d.is_dir() && seen.insert((id.clone(), d.clone())));
    out
}

struct LibraryGame<'a> {
    launcher: String,
    base: PathBuf,
    dir_name: String,
    entry: &'a LudusaviGame,
}

fn library_games<'a>(ctx: &'a ScanContext) -> Vec<LibraryGame<'a>> {
    let Some(index) = ctx.index.as_ref() else { return Vec::new() };
    let mut out: Vec<LibraryGame> = Vec::new();
    // The games the launchers list, in the folders they put them in.
    for g in &ctx.launchers.games {
        let Some(entry) = g.steam.and_then(|id| index.by_steam(id)).or_else(|| index.by_title(&g.title)) else { continue };
        let base = game_folder(g, entry);
        let dir_name = base.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        out.push(LibraryGame { launcher: g.launcher.to_string(), base, dir_name, entry });
    }
    // Every other folder in a library, by its name.
    for (launcher, dir) in library_dirs(ctx) {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            if !e.path().is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(entry) = index.by_install_dir(&name).into_iter().next().or_else(|| index.by_title(&name)) else { continue };
            if out.iter().any(|g| g.base == e.path() || (g.launcher == launcher && std::ptr::eq(g.entry, entry))) {
                continue;
            }
            out.push(LibraryGame { launcher: launcher.clone(), base: e.path(), dir_name: name, entry });
        }
    }
    out
}

/// The game's own folder in the one the launcher made: the folder named as Ludusavi knows the
/// game, else the executable's, else the launcher's.
fn game_folder(g: &LauncherGame, entry: &LudusaviGame) -> PathBuf {
    let named = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| entry.install.iter().any(|i| i.eq_ignore_ascii_case(n)));
    let exe_dir = g.exe.as_deref().filter(|e| e.is_file()).and_then(Path::parent);
    let above_exe = exe_dir.into_iter().flat_map(Path::ancestors).take_while(|a| a.starts_with(&g.root)).map(Path::to_path_buf);
    let below_root = std::fs::read_dir(&g.root).into_iter().flatten().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir());
    above_exe
        .chain(std::iter::once(g.root.clone()))
        .chain(below_root)
        .find(named)
        .or_else(|| exe_dir.map(Path::to_path_buf))
        .unwrap_or_else(|| g.root.clone())
}

fn identity(entry: &LudusaviGame) -> GameIdentity {
    let mut keys = vec![format!("ludusavi:{}", normalize_title(&entry.name))];
    if let Some(id) = entry.steam {
        keys.push(format!("steam:{id}"));
    }
    keys.push(title_key("pc", &entry.name));
    GameIdentity { keys, title: entry.name.clone(), system: "pc".into(), steam_appid: entry.steam, title_is_guess: false }
}

/// The launchers that run games in Wine prefixes: (id, the label of their prefixes).
pub const PREFIX_APPS: &[(&str, &str)] = &[
    ("wine", "Wine"),
    ("lutris", "Lutris"),
    ("heroic", "Heroic"),
    ("bottles", "Bottles"),
    ("hydra", "Hydra"),
    ("ankergames", "AnkerGames"),
    ("steam", "Non-Steam (Proton)"),
];

fn children(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default()
}

/// The prefixes in a folder set by hand: the folder itself, or the folders in it (Heroic, Lutris
/// and Bottles keep one per game), each maybe with Proton's `pfx`.
pub fn prefixes_in(dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![dir.to_path_buf(), dir.join("pfx")];
    for c in children(dir) {
        v.push(c.join("pfx"));
        v.push(c.join("prefix"));
        v.push(c);
    }
    v.retain(|p| is_wine_prefix(p));
    v
}

/// Wine prefixes on this machine: (label, prefix).
pub fn wine_prefixes(ctx: &ScanContext) -> Vec<(String, PathBuf)> {
    if cfg!(windows) {
        return Vec::new();
    }
    let home = &ctx.home;
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    // Folders set by hand first, so they keep the launcher's name.
    for (id, label) in PREFIX_APPS {
        let legacy = if *id == "wine" { ctx.config.extra_prefixes.as_slice() } else { &[] };
        for dir in ctx.config.app_dirs(id).iter().chain(legacy) {
            out.extend(prefixes_in(dir).into_iter().map(|p| (label.to_string(), p)));
        }
    }
    out.push(("Wine".into(), home.join(".wine")));
    for p in children(home.join("Games")) {
        out.push(("Lutris".into(), p.clone()));
        out.push(("Lutris".into(), p.join("prefix")));
    }
    for p in children(home.join("Games/Heroic/Prefixes/default")).into_iter().chain(children(home.join("Games/Heroic/Prefixes"))) {
        out.push(("Heroic".into(), p.clone()));
        out.push(("Heroic".into(), p.join("pfx")));
    }
    for p in children(home.join(".local/share/bottles/bottles"))
        .into_iter()
        .chain(children(home.join(".var/app/com.usebottles.bottles/data/bottles/bottles")))
    {
        out.push(("Bottles".into(), p));
    }
    for (label, roots) in [
        ("Hydra", vec![home.join(".local/share/hydralauncher"), home.join(".config/hydralauncher")]),
        ("AnkerGames", vec![home.join(".local/share/ankergames"), home.join(".config/ankergames"), home.join("AnkerGames")]),
    ] {
        for r in roots {
            for e in walkdir::WalkDir::new(r).max_depth(4).into_iter().filter_map(|e| e.ok()) {
                if e.file_type().is_dir() && e.file_name() == "drive_c" {
                    if let Some(p) = e.path().parent() {
                        out.push((label.into(), p.to_path_buf()));
                    }
                }
            }
        }
    }
    // The prefixes the launchers name. Proton keeps the prefix in `pfx`.
    for (id, p) in &ctx.launchers.prefixes {
        out.push((launcher_label(id).into(), p.join("pfx")));
        out.push((launcher_label(id).into(), p.clone()));
    }
    // Non-Steam games added to Steam (common on the Steam Deck) run in their own Proton prefix.
    let installed = ctx.installed_steam_ids();
    for install in &ctx.steam {
        for (id, pfx) in install.all_prefixes() {
            if !installed.contains(&id) {
                out.push(("Non-Steam (Proton)".into(), pfx));
            }
        }
    }
    let on = |label: &str| PREFIX_APPS.iter().find(|(_, l)| *l == label).is_none_or(|(id, _)| ctx.enabled(id));
    let mut seen = HashSet::new();
    out.retain(|(label, p)| on(label) && is_wine_prefix(p) && seen.insert(std::fs::canonicalize(p).unwrap_or(p.clone())));
    out
}

/// One scanning context: native Windows, native Linux/macOS or a Wine prefix.
struct Context {
    os: &'static str,
    label: String,
    key: String,
    roots: RootMap,
    ci: bool,
}

fn contexts(ctx: &ScanContext) -> Vec<Context> {
    let mut out = vec![Context {
        os: native_os(),
        label: "PC".into(),
        key: "native".into(),
        roots: native_roots(&ctx.home),
        ci: cfg!(windows),
    }];
    for (label, pfx) in wine_prefixes(ctx) {
        out.push(Context { os: "windows", key: pfx.display().to_string(), label, roots: wine_roots(&pfx), ci: true });
    }
    out
}

pub fn scan(ctx: &ScanContext) -> Vec<DetectedSource> {
    let mut out = Vec::new();
    let installed_steam = ctx.installed_steam_ids();
    let library = library_games(ctx);
    let attribution: HashMap<String, &str> =
        library.iter().map(|g| (normalize_title(&g.entry.name), launcher_label(&g.launcher))).collect();

    for c in contexts(ctx) {
        let mut resolver = CiResolver::new(c.ci);
        out.extend(scan_steam_emus(&c, &mut resolver, ctx));

        let Some(index) = ctx.index.as_ref() else { continue };
        for entry in &index.index.games {
            if entry.steam.is_some_and(|id| installed_steam.contains(&id)) {
                continue; // handled by the Steam adapter
            }
            let pctx = PathCtx { os: c.os, roots: &c.roots, steam_id: entry.steam, install_dir_name: None };
            let patterns = ludusavi_patterns(&entry.files, &pctx);
            if patterns.is_empty() {
                continue;
            }
            match fsglob::collect_with(&mut resolver, &c.roots, &patterns) {
                Ok(files) if !files.is_empty() => {
                    if files.iter().all(|f| ctx.claimed.iter().any(|d| f.abs.starts_with(d))) {
                        continue;
                    }
                }
                _ => continue,
            }
            let launcher = attribution.get(&normalize_title(&entry.name)).copied();
            let label = match (launcher, c.label.as_str()) {
                (Some(l), "PC") => l.to_string(),
                (Some(l), other) if l == other => l.to_string(),
                (Some(l), other) => format!("{l} ({other})"),
                (None, other) => other.to_string(),
            };
            out.push(DetectedSource {
                id: source_id(&["pc", &entry.name, &c.key]),
                identity: identity(entry),
                kind: if c.key == "native" { "pc".into() } else { "wine".into() },
                label,
                display_root: if c.key == "native" { "This PC".into() } else { c.key.clone() },
                roots: c.roots.clone(),
                patterns,
                case_insensitive: c.ci,
                default_mode: SyncMode::Sync,
                potential: false,
                format: None,
            });
        }
    }

    // Saves inside the game folder (`<base>`) of games in launcher libraries.
    for g in &library {
        if g.entry.steam.is_some_and(|id| installed_steam.contains(&id)) {
            continue;
        }
        let mut roots = RootMap::new();
        roots.insert("<base>".into(), g.base.clone());
        let pctx = PathCtx { os: "windows", roots: &roots, steam_id: g.entry.steam, install_dir_name: Some(&g.dir_name) };
        let patterns = ludusavi_patterns(&g.entry.files, &pctx);
        if patterns.is_empty() {
            continue;
        }
        if !fsglob::collect(&roots, &patterns, true).map(|f| !f.is_empty()).unwrap_or(false) {
            continue;
        }
        out.push(DetectedSource {
            id: source_id(&["pc-base", &g.entry.name, &g.base.to_string_lossy()]),
            identity: identity(g.entry),
            kind: g.launcher.clone(),
            label: launcher_label(&g.launcher).to_string(),
            display_root: g.base.display().to_string(),
            roots,
            patterns,
            case_insensitive: true,
            default_mode: SyncMode::Sync,
            potential: false,
            format: None,
        });
    }
    out
}

fn scan_steam_emus(c: &Context, resolver: &mut CiResolver, ctx: &ScanContext) -> Vec<DetectedSource> {
    let mut out = Vec::new();
    for (emu, base) in STEAM_EMUS {
        let Some((token, rest)) = fsglob::split_token(base) else { continue };
        let Some(root) = c.roots.get(token) else { continue };
        let comps: Vec<&str> = rest.split('/').collect();
        let Some(dir) = resolver.resolve(root, &comps) else { continue };
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            let Ok(appid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
            let remote = e.path().join("remote");
            let has_files = walkdir::WalkDir::new(&remote).max_depth(8).into_iter().filter_map(|e| e.ok()).any(|e| e.file_type().is_file());
            if !has_files {
                continue;
            }
            out.push(emu_source(ctx, c, emu, appid, remote, false));
        }
    }
    out
}

fn emu_source(ctx: &ScanContext, c: &Context, emu: &str, appid: u32, remote: PathBuf, potential: bool) -> DetectedSource {
    let entry = ctx.index.as_ref().and_then(|i| i.by_steam(appid));
    let (title, guess) = match entry {
        Some(e) => (e.name.clone(), false),
        None => (format!("Steam app {appid}"), true),
    };
    let mut keys = vec![format!("steam:{appid}")];
    if let Some(e) = entry {
        keys.push(format!("ludusavi:{}", normalize_title(&e.name)));
    }
    let mut roots = RootMap::new();
    roots.insert("<steamRemote>".into(), remote.clone());
    let label = if c.label == "PC" { format!("Steam emulator ({emu})") } else { format!("{emu} ({})", c.label) };
    DetectedSource {
        id: source_id(&["steam-emu", emu, &appid.to_string(), &c.key]),
        identity: GameIdentity { keys, title, system: "pc".into(), steam_appid: Some(appid), title_is_guess: guess },
        kind: "steam-emu".into(),
        label,
        display_root: remote.display().to_string(),
        roots,
        patterns: vec!["<steamRemote>".into()],
        case_insensitive: c.ci,
        default_mode: SyncMode::Sync,
        potential,
        format: None,
    }
}

/// A game from another device can land here when it is installed in a launcher
/// library (Windows) or a Steam emulator already created its folder.
pub fn candidate(ctx: &ScanContext, game: &Game) -> Option<DetectedSource> {
    let index = ctx.index.as_ref()?;
    let steam_id = game.keys.iter().find_map(|k| k.strip_prefix("steam:")?.parse::<u32>().ok());
    let entry = steam_id.and_then(|id| index.by_steam(id)).or_else(|| index.by_title(&game.title));

    // Steam emulator folder exists for this app id → restore into its `remote` folder.
    if let Some(appid) = steam_id {
        for c in contexts(ctx) {
            let mut resolver = CiResolver::new(c.ci);
            for (emu, base) in STEAM_EMUS {
                let Some((token, rest)) = fsglob::split_token(base) else { continue };
                let Some(root) = c.roots.get(token) else { continue };
                let mut comps: Vec<&str> = rest.split('/').collect();
                let id = appid.to_string();
                comps.push(&id);
                if let Some(dir) = resolver.resolve(root, &comps) {
                    return Some(emu_source(ctx, &c, emu, appid, dir.join("remote"), true));
                }
            }
        }
    }

    // Installed in a launcher library on Windows → native save locations.
    let entry = entry?;
    if !cfg!(windows) {
        return None;
    }
    let lib = library_games(ctx).into_iter().find(|g| std::ptr::eq(g.entry, entry))?;
    let mut roots = native_roots(&ctx.home);
    roots.insert("<base>".into(), lib.base.clone());
    let patterns = ludusavi_patterns(
        &entry.files,
        &PathCtx { os: "windows", roots: &roots, steam_id: entry.steam, install_dir_name: Some(&lib.dir_name) },
    );
    if patterns.is_empty() {
        return None;
    }
    Some(DetectedSource {
        id: source_id(&["pc", &entry.name, "native"]),
        identity: identity(entry),
        kind: "pc".into(),
        label: launcher_label(&lib.launcher).to_string(),
        display_root: lib.base.display().to_string(),
        roots,
        patterns,
        case_insensitive: true,
        default_mode: SyncMode::Sync,
        potential: true,
        format: None,
    })
}

#[cfg(test)]
mod tests;
