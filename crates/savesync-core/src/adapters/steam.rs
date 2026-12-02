//! Steam: installed games (native and Proton) plus Steam Cloud `remote` folders.
//!
//! Games that already use Steam Cloud default to `backup` mode: SaveSync keeps
//! versioned checkpoints but does not fight Steam over the files. Switch the
//! source to `sync` to share saves with non-Steam copies (e.g. a Hydra install).

use super::{native_os, native_roots, source_id, wine_roots, ludusavi_patterns, DetectedSource, PathCtx, ScanContext};
use crate::fsglob::{self, CiResolver, RootMap};
use crate::model::{Game, GameIdentity, SyncMode};
use crate::vdf;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct SteamInstall {
    pub root: PathBuf,
    pub libraries: Vec<PathBuf>,
    pub apps: Vec<SteamApp>,
    pub user_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SteamApp {
    pub appid: u32,
    pub name: String,
    pub installdir: String,
    pub library: PathBuf,
}

impl SteamApp {
    pub fn install_path(&self) -> PathBuf {
        self.library.join("steamapps").join("common").join(&self.installdir)
    }
}

impl SteamInstall {
    /// Proton prefix of an app, if it exists and has been initialised.
    pub fn proton_prefix(&self, app: &SteamApp) -> Option<PathBuf> {
        let candidates = [&app.library, &self.root];
        candidates
            .iter()
            .map(|lib| lib.join("steamapps").join("compatdata").join(app.appid.to_string()).join("pfx"))
            .find(|p| super::is_wine_prefix(p))
    }

    /// All initialised Proton prefixes, keyed by compatdata id (includes non-Steam shortcuts).
    pub fn all_prefixes(&self) -> Vec<(u32, PathBuf)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for lib in &self.libraries {
            let Ok(rd) = std::fs::read_dir(lib.join("steamapps").join("compatdata")) else { continue };
            for e in rd.filter_map(|e| e.ok()) {
                let Ok(id) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
                let pfx = e.path().join("pfx");
                if super::is_wine_prefix(&pfx) && seen.insert(id) {
                    out.push((id, pfx));
                }
            }
        }
        out
    }
}

fn candidate_roots(home: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") {
            if let Ok(p) = key.get_value::<String, _>("SteamPath") {
                v.push(PathBuf::from(p));
            }
        }
        v.push(PathBuf::from("C:\\Program Files (x86)\\Steam"));
        v.push(PathBuf::from("C:\\Program Files\\Steam"));
    }
    #[cfg(target_os = "macos")]
    v.push(home.join("Library/Application Support/Steam"));
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        v.push(home.join(".local/share/Steam"));
        v.push(home.join(".steam/steam"));
        v.push(home.join(".steam/debian-installation"));
        v.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        v.push(home.join("snap/steam/common/.local/share/Steam"));
    }
    let _ = home;
    v
}

/// The Steam installs here: `extra` (folders set by hand) first, then the usual places.
pub fn find_installs(home: &Path, extra: &[PathBuf]) -> Vec<SteamInstall> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in extra.iter().cloned().chain(candidate_roots(home)) {
        if !root.join("steamapps").is_dir() {
            continue;
        }
        let canon = std::fs::canonicalize(&root).unwrap_or(root.clone());
        if !seen.insert(canon.clone()) {
            continue;
        }
        let mut libraries = vec![canon.clone()];
        if let Ok(text) = std::fs::read_to_string(canon.join("steamapps").join("libraryfolders.vdf")) {
            if let Some(doc) = vdf::parse(&text) {
                if let Some(lf) = doc.get("libraryfolders") {
                    for (_, entry) in lf.entries() {
                        if let Some(p) = entry.str("path") {
                            let p = std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p));
                            if !libraries.contains(&p) {
                                libraries.push(p);
                            }
                        }
                    }
                }
            }
        }
        let mut apps = Vec::new();
        for lib in &libraries {
            apps.extend(read_apps(lib));
        }
        let user_ids = std::fs::read_dir(canon.join("userdata"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.chars().all(|c| c.is_ascii_digit()) && n != "0")
                    .collect()
            })
            .unwrap_or_default();
        out.push(SteamInstall { root: canon, libraries, apps, user_ids });
    }
    out
}

fn read_apps(library: &Path) -> Vec<SteamApp> {
    let Ok(rd) = std::fs::read_dir(library.join("steamapps")) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        let Some(doc) = vdf::parse(&text) else { continue };
        let Some(state) = doc.get("AppState") else { continue };
        let (Some(appid), Some(title), Some(dir)) = (state.str("appid"), state.str("name"), state.str("installdir")) else { continue };
        let Ok(appid) = appid.parse::<u32>() else { continue };
        if is_tool(appid, title) {
            continue;
        }
        out.push(SteamApp { appid, name: title.to_string(), installdir: dir.to_string(), library: library.to_path_buf() });
    }
    out
}

fn is_tool(appid: u32, name: &str) -> bool {
    const TOOL_IDS: &[u32] = &[228980, 1070560, 1391110, 1628350, 1493710, 2180100, 2348590, 1826330];
    TOOL_IDS.contains(&appid)
        || name.starts_with("Proton")
        || name.starts_with("Steam Linux Runtime")
        || name.starts_with("Steamworks")
        || name.contains("Redistributable")
}

fn identity(app: &SteamApp) -> GameIdentity {
    GameIdentity {
        keys: vec![format!("steam:{}", app.appid)],
        title: app.name.clone(),
        system: "pc".into(),
        steam_appid: Some(app.appid),
        title_is_guess: false,
    }
}

/// Sources for one installed app: Steam Cloud remote folders + Ludusavi locations.
fn app_sources(ctx: &ScanContext, install: &SteamInstall, app: &SteamApp, resolver: &mut CiResolver) -> Vec<DetectedSource> {
    let mut out = Vec::new();

    for uid in &install.user_ids {
        let remote = install.root.join("userdata").join(uid).join(app.appid.to_string()).join("remote");
        if remote.is_dir() && dir_has_files(&remote) {
            let mut roots = RootMap::new();
            roots.insert("<steamRemote>".into(), remote.clone());
            out.push(DetectedSource {
                id: source_id(&["steam-cloud", &app.appid.to_string(), uid]),
                identity: identity(app),
                kind: "steam-cloud".into(),
                label: "Steam Cloud".into(),
                display_root: remote.display().to_string(),
                roots,
                patterns: vec!["<steamRemote>".into()],
                case_insensitive: false,
                default_mode: SyncMode::Backup,
                potential: false,
                format: None,
            });
        }
    }

    let Some(entry) = ctx.index.as_ref().and_then(|i| i.by_steam(app.appid)) else { return out };
    let mode = if entry.cloud_steam { SyncMode::Backup } else { SyncMode::Sync };
    let base = app.install_path();

    // Proton prefix first (Linux), then native.
    let mut contexts: Vec<(&str, &str, RootMap, bool)> = Vec::new();
    if !cfg!(windows) {
        if let Some(pfx) = install.proton_prefix(app) {
            let mut roots = wine_roots(&pfx);
            roots.insert("<base>".into(), base.clone());
            contexts.push(("windows", "Steam (Proton)", roots, true));
        }
    }
    let mut roots = native_roots(&ctx.home);
    roots.insert("<base>".into(), base.clone());
    contexts.push((native_os(), "Steam", roots, cfg!(windows)));

    for (os, label, roots, ci) in contexts {
        let pctx = PathCtx { os, roots: &roots, steam_id: Some(app.appid), install_dir_name: Some(&app.installdir) };
        let patterns = ludusavi_patterns(&entry.files, &pctx);
        if patterns.is_empty() {
            continue;
        }
        let mut res = CiResolver::new(ci);
        let r = if ci { &mut res } else { &mut *resolver };
        let found = fsglob::collect_with(r, &roots, &patterns).map(|f| !f.is_empty()).unwrap_or(false);
        if !found {
            continue;
        }
        out.push(DetectedSource {
            id: source_id(&["steam", &app.appid.to_string(), label]),
            identity: identity(app),
            kind: "steam".into(),
            label: label.into(),
            display_root: base.display().to_string(),
            roots,
            patterns,
            case_insensitive: ci,
            default_mode: mode,
            potential: false,
            format: None,
        });
    }
    out
}

fn dir_has_files(dir: &Path) -> bool {
    walkdir::WalkDir::new(dir).max_depth(8).into_iter().filter_map(|e| e.ok()).any(|e| e.file_type().is_file())
}

pub fn scan(ctx: &ScanContext) -> Vec<DetectedSource> {
    let mut out = Vec::new();
    let mut resolver = CiResolver::new(false);
    for install in &ctx.steam {
        for app in &install.apps {
            out.extend(app_sources(ctx, install, app, &mut resolver));
        }
    }
    out
}

/// An installed Steam game that has no local save yet can receive one.
pub fn candidate(ctx: &ScanContext, game: &Game) -> Option<DetectedSource> {
    let appid = game.keys.iter().find_map(|k| k.strip_prefix("steam:")?.parse::<u32>().ok())?;
    let (install, app) = ctx.steam.iter().find_map(|i| i.apps.iter().find(|a| a.appid == appid).map(|a| (i, a)))?;
    let entry = ctx.index.as_ref()?.by_steam(appid)?;
    let base = app.install_path();
    let (os, label, mut roots, ci) = if !cfg!(windows) && install.proton_prefix(app).is_some() {
        ("windows", "Steam (Proton)", wine_roots(&install.proton_prefix(app)?), true)
    } else {
        (native_os(), "Steam", native_roots(&ctx.home), cfg!(windows))
    };
    roots.insert("<base>".into(), base.clone());
    let patterns = ludusavi_patterns(&entry.files, &PathCtx { os, roots: &roots, steam_id: Some(appid), install_dir_name: Some(&app.installdir) });
    if patterns.is_empty() {
        return None;
    }
    Some(DetectedSource {
        id: source_id(&["steam", &appid.to_string(), label]),
        identity: identity(app),
        kind: "steam".into(),
        label: label.into(),
        display_root: base.display().to_string(),
        roots,
        patterns,
        case_insensitive: ci,
        default_mode: if entry.cloud_steam { SyncMode::Backup } else { SyncMode::Sync },
        potential: true,
        format: None,
    })
}
