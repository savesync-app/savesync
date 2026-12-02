//! Hydra Launcher and AnkerGames: their game folders and prefixes, read from the launchers' own
//! files, so they need no setup.
//!
//! - Hydra (Electron) keeps a LevelDB in `<config>/hydralauncher/hydra-db`, with the key
//!   `userPreferences` and the sublevels `!games!` and `!downloads!` (`src/main/level` in its
//!   source). A game's prefix is its `winePrefixPath`, else `<defaultWinePrefixPath>/<objectId>`,
//!   else `<config>/hydralauncher/wine-prefixes/<objectId>` (`src/main/services/wine.ts`).
//! - AnkerGames (Tauri) keeps `library.json` and `preferences.json` in
//!   `<config>/net.ankergames.launcher`, and a prefix per game in `Prefixes` beside the games.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

pub const HYDRA: &str = "hydra";
pub const ANKER: &str = "ankergames";

/// A game a launcher installed.
#[derive(Debug, Clone, PartialEq)]
pub struct LauncherGame {
    pub launcher: &'static str,
    pub title: String,
    pub steam: Option<u32>,
    /// The folder the launcher put it in.
    pub root: PathBuf,
    /// Its executable, when the launcher knows it.
    pub exe: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub struct Found {
    /// The launchers whose data folder is here.
    pub installed: Vec<&'static str>,
    /// Folders the launchers install games into.
    pub libraries: Vec<(&'static str, PathBuf)>,
    pub games: Vec<LauncherGame>,
    /// Wine and Proton prefixes, some of them maybe not there.
    pub prefixes: Vec<(&'static str, PathBuf)>,
}

impl Found {
    /// Leaves out the launchers `on` says no to.
    pub fn keep(&mut self, on: impl Fn(&str) -> bool) {
        self.installed.retain(|l| on(l));
        self.libraries.retain(|(l, _)| on(l));
        self.games.retain(|g| on(g.launcher));
        self.prefixes.retain(|(l, _)| on(l));
    }

    fn library(&mut self, launcher: &'static str, dir: PathBuf) {
        if !self.libraries.iter().any(|(l, d)| *l == launcher && *d == dir) {
            self.libraries.push((launcher, dir));
        }
    }
}

/// Reads what Hydra and AnkerGames know on this machine. Electron and Tauri keep their data
/// in `%AppData%`, `~/Library/Application Support` or `~/.config`.
pub fn find(home: &Path) -> Found {
    let mut found = Found::default();
    let Some(config) = dirs::config_dir() else { return found };
    let hydra_dir = config.join("hydralauncher");
    if hydra_dir.is_dir() {
        found.installed.push(HYDRA);
        let db = crate::leveldb::read(&hydra_dir.join("hydra-db")).unwrap_or_default();
        hydra(&db, &hydra_dir, home, dirs::download_dir(), &mut found);
    }
    let anker_dir = config.join("net.ankergames.launcher");
    if anker_dir.is_dir() {
        found.installed.push(ANKER);
    }
    let json = |name: &str| std::fs::read(anker_dir.join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    anker(&json("library.json"), &json("preferences.json"), &mut found);
    found.libraries.retain(|(_, d)| d.is_dir());
    found.games.retain(|g| g.root.is_dir());
    found
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct HydraPrefs {
    downloads_path: Option<String>,
    default_wine_prefix_path: Option<String>,
    optional_downloads_paths: Option<Vec<String>>,
    download_directories: Option<Vec<HydraDir>>,
}

#[derive(Deserialize)]
struct HydraDir {
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HydraGame {
    title: String,
    object_id: String,
    shop: String,
    #[serde(default)]
    is_deleted: bool,
    executable_path: Option<String>,
    wine_prefix_path: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HydraDownload {
    download_path: String,
    folder_name: Option<String>,
}

/// Hydra's database: `dir` is its data folder, `downloads` the system's Downloads folder,
/// where Hydra saves unless `downloadsPath` says otherwise.
fn hydra(db: &HashMap<Vec<u8>, Vec<u8>>, dir: &Path, home: &Path, downloads: Option<PathBuf>, found: &mut Found) {
    let sub = |prefix: &'static str| {
        db.iter().filter_map(move |(k, v)| Some((std::str::from_utf8(k.strip_prefix(prefix.as_bytes())?).ok()?, v)))
    };
    let prefs: HydraPrefs = db.get(b"userPreferences".as_slice()).and_then(|v| serde_json::from_slice(v).ok()).unwrap_or_default();
    let expand = |p: &str| match p.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(p),
    };

    if let Some(d) = prefs.downloads_path.as_deref().map(expand).or(downloads) {
        found.library(HYDRA, d);
    }
    for d in prefs.optional_downloads_paths.iter().flatten() {
        found.library(HYDRA, expand(d));
    }
    for d in prefs.download_directories.iter().flatten() {
        found.library(HYDRA, expand(&d.path));
    }

    // Where each download went: `<downloadPath>/<folderName>`.
    let mut folders: HashMap<&str, PathBuf> = HashMap::new();
    for (key, v) in sub("!downloads!") {
        let Ok(d) = serde_json::from_slice::<HydraDownload>(v) else { continue };
        let lib = expand(&d.download_path);
        if let Some(name) = d.folder_name.filter(|n| !n.is_empty()) {
            folders.insert(key, lib.join(name));
        }
        found.library(HYDRA, lib);
    }

    let prefixes = prefs.default_wine_prefix_path.as_deref().map(expand).unwrap_or_else(|| dir.join("wine-prefixes"));
    for (key, v) in sub("!games!") {
        let Ok(g) = serde_json::from_slice::<HydraGame>(v) else { continue };
        if g.is_deleted {
            continue;
        }
        found.prefixes.push((HYDRA, g.wine_prefix_path.as_deref().map(expand).unwrap_or_else(|| prefixes.join(&g.object_id))));
        let exe = g.executable_path.as_deref().filter(|p| !p.is_empty()).map(expand);
        // The download's folder, unless the game was pointed at an executable somewhere else.
        let root = match (folders.get(key), &exe) {
            (Some(f), Some(e)) if e.starts_with(f) => f.clone(),
            (Some(f), None) => f.clone(),
            (_, Some(e)) => match e.parent() {
                Some(p) => p.to_path_buf(),
                None => continue,
            },
            (None, None) => continue,
        };
        let steam = if g.shop == "steam" { g.object_id.parse().ok() } else { None };
        found.games.push(LauncherGame { launcher: HYDRA, title: g.title, steam, root, exe });
    }
    found.prefixes.push((HYDRA, dir.join("wine-prefix")));
}

/// AnkerGames' `library.json` (`{"games": {id: game}}`) and `preferences.json`.
fn anker(library: &Value, prefs: &Value, found: &mut Found) {
    let path = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(|s| PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(s)));
    if let Some(d) = path(&prefs["library_root"]) {
        found.library(ANKER, d);
    }
    let games: Vec<(String, &Value)> = match &library["games"] {
        Value::Object(m) => m.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(a) => a.iter().map(|g| (g["game_id"].as_str().unwrap_or_default().to_string(), g)).collect(),
        _ => Vec::new(),
    };
    for (id, g) in games {
        let Some(root) = path(&g["root"]) else { continue };
        if g["uninstalling"].as_bool() == Some(true) {
            continue;
        }
        let lib = path(&g["library_root"]).or_else(|| root.parent().map(Path::to_path_buf));
        if let Some(prefix) = path(&g["prefix_library"]) {
            found.prefixes.push((ANKER, prefix));
        }
        if let Some(lib) = lib {
            if !id.is_empty() {
                found.prefixes.push((ANKER, lib.join("Prefixes").join(&id)));
            }
            found.library(ANKER, lib);
        }
        let exe = [&g["launch_profiles"][0]["executable"], &g["executable"]].into_iter().find_map(|v| v.as_str().filter(|s| !s.is_empty()));
        // The catalogue's app id, or the game's own.
        let steam = [&g["source"]["source"]["steam_app_id"], &g["steam_app_id"]].into_iter().find_map(|v| match v {
            Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        });
        let title = g["title"].as_str().map(str::to_string).or_else(|| Some(root.file_name()?.to_string_lossy().into_owned()));
        found.games.push(LauncherGame {
            launcher: ANKER,
            title: title.unwrap_or_default(),
            steam: steam.filter(|&n| n > 0),
            exe: exe.map(|e| root.join(e)),
            root,
        });
    }
}

#[cfg(test)]
mod tests;
