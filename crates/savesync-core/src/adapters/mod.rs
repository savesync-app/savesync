//! Adapters find save games on this machine and describe them as [`DetectedSource`]s.
//!
//! | adapter     | finds                                                                  |
//! |-------------|------------------------------------------------------------------------|
//! | `steam`     | Steam games (native + Proton), Steam Cloud `remote` folders             |
//! | `switch`    | Eden, Lichii, Eglantine, Citron, Sudachi, Suyu, Torzu, yuzu, Ryujinx      |
//! | `pc`        | Hydra / AnkerGames / any Windows game (native or Wine) via Ludusavi, Steam emulator saves |
//! | `recomp`    | Recompiled ports (Zelda 64: Recompiled, Unleashed Recompiled, …)       |
//! | `retroarch` | RetroArch save RAM                                                     |
//! | `emudeck`   | EmuDeck's emulators (DuckStation, PCSX2, PPSSPP, RPCS3, Dolphin, …); hands its Switch emulators and RetroArch to their adapters |
//! | `custom`    | folders the user added by hand                                         |

pub mod apps;
pub mod emudeck;
pub mod launchers;
pub mod pc;
pub mod recomp;
pub mod retroarch;
pub mod steam;
pub mod switch;

use crate::config::AgentConfig;
use crate::fsglob::{self, Matcher, RootMap};
use crate::ludusavi::{IndexLookup, LudusaviIndex, LudusaviPath};
use crate::model::{Game, GameIdentity, SourceReport, SyncMode};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DetectedSource {
    /// Stable id of this source on this device.
    pub id: String,
    pub identity: GameIdentity,
    pub kind: String,
    pub label: String,
    pub display_root: String,
    pub roots: RootMap,
    pub patterns: Vec<String>,
    pub case_insensitive: bool,
    pub default_mode: SyncMode,
    /// No save exists here yet, but this source can receive one from another device.
    pub potential: bool,
    /// Set when SaveSync can convert this source's save into other formats and back.
    pub format: Option<crate::convert::SaveFormat>,
}

impl DetectedSource {
    pub fn report(&self, mode: SyncMode) -> SourceReport {
        SourceReport {
            local_id: self.id.clone(),
            kind: self.kind.clone(),
            label: self.label.clone(),
            root: self.display_root.clone(),
            mode,
        }
    }

    pub fn matcher(&self) -> anyhow::Result<Matcher> {
        Matcher::new(&self.patterns, self.case_insensitive)
    }

    pub fn collect(&self) -> anyhow::Result<Vec<fsglob::LocalFile>> {
        fsglob::collect(&self.roots, &self.patterns, self.case_insensitive)
    }
}

/// Existing folders behind the fixed part of a source's patterns (never a bare root such as AppData).
pub fn static_dirs(src: &DetectedSource) -> Vec<PathBuf> {
    const WHOLE_ROOT: &[&str] = &["<save>", "<deviceSave>", "<steamRemote>", "<recomp>", "<custom>", "<retroarch>"];
    let whole_root = |t: &str| WHOLE_ROOT.contains(&t) || emudeck::tokens().any(|e| e == t);
    let mut out = Vec::new();
    let mut resolver = fsglob::CiResolver::new(src.case_insensitive);
    for p in &src.patterns {
        let Some((token, rest)) = fsglob::split_token(p) else { continue };
        let Some(base) = src.roots.get(token) else { continue };
        let comps: Vec<&str> = rest.split('/').filter(|c| !c.is_empty()).take_while(|c| !fsglob::has_glob(c)).collect();
        if comps.is_empty() && !whole_root(token) {
            continue;
        }
        if let Some(dir) = resolver.resolve(base, &comps) {
            let dir = if dir.is_file() { dir.parent().map(Path::to_path_buf).unwrap_or(dir) } else { dir };
            if dir.is_dir() {
                out.push(dir);
            }
        }
    }
    out
}

pub fn source_id(parts: &[&str]) -> String {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update(&[0]);
    }
    h.finalize().to_hex()[..16].to_string()
}

/// Everything adapters need while scanning.
pub struct ScanContext<'a> {
    pub config: &'a AgentConfig,
    pub home: PathBuf,
    pub index: Option<IndexLookup<'a>>,
    pub steam: Vec<steam::SteamInstall>,
    /// Folders already covered by a more specific adapter; the generic PC scan skips them.
    pub claimed: Vec<PathBuf>,
    /// EmuDeck's `Emulation/saves`, when it is set up here.
    pub emudeck: Option<emudeck::EmuDeck>,
    /// The games, folders and prefixes of Hydra and AnkerGames.
    pub launchers: launchers::Found,
}

impl<'a> ScanContext<'a> {
    pub fn new(config: &'a AgentConfig, index: Option<&'a LudusaviIndex>) -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let steam = steam::find_installs(&home, config.app_dirs("steam"));
        // EmuDeck off: none of its folders, also not for the Switch emulators and RetroArch.
        let emudeck = if config.enabled("emudeck") { emudeck::find(&home, config.app_dirs("emudeck")) } else { None };
        let mut launchers = launchers::find(&home);
        launchers.keep(|id| config.enabled(id));
        ScanContext { config, home, index: index.map(|i| i.lookup()), steam, claimed: Vec::new(), emudeck, launchers }
    }

    /// Whether an adapter or a single launcher or emulator is on.
    pub fn enabled(&self, id: &str) -> bool {
        self.config.enabled(id)
    }

    /// Steam app ids installed through Steam on this machine.
    pub fn installed_steam_ids(&self) -> HashSet<u32> {
        self.steam.iter().flat_map(|s| s.apps.iter().map(|a| a.appid)).collect()
    }
}

/// Scans the whole machine.
pub fn scan_all(config: &AgentConfig, index: Option<&LudusaviIndex>) -> Vec<DetectedSource> {
    let mut ctx = ScanContext::new(config, index);
    let mut out = Vec::new();
    if ctx.enabled("steam") {
        out.extend(steam::scan(&ctx));
    }
    if ctx.enabled("switch") {
        out.extend(switch::scan(&ctx));
    }
    if ctx.enabled("recomp") {
        out.extend(recomp::scan(&ctx));
    }
    if ctx.enabled("retroarch") {
        out.extend(retroarch::scan(&ctx));
    }
    // EmuDeck's emulators and the ones in folders set by hand; each can be off on its own.
    out.extend(emudeck::scan(&ctx));
    out.extend(custom_sources(&ctx));
    if ctx.enabled("pc") {
        // Recomps and emulators are often in the Ludusavi manifest too; keep the specific source.
        ctx.claimed = out.iter().flat_map(static_dirs).collect();
        out.extend(pc::scan(&ctx));
    }
    let mut seen = HashSet::new();
    out.retain(|s| seen.insert(s.id.clone()));
    out
}

/// For games that exist on the server but have no save on this machine yet, finds
/// places where they could be restored (e.g. an installed Steam game, a Switch
/// emulator with a user profile, an installed recomp).
pub fn candidates(config: &AgentConfig, index: Option<&LudusaviIndex>, games: &[Game]) -> Vec<(String, DetectedSource)> {
    let ctx = ScanContext::new(config, index);
    let mut out = Vec::new();
    for game in games {
        if game.head.is_none() {
            continue;
        }
        let found = (ctx.enabled("steam").then(|| steam::candidate(&ctx, game)).flatten())
            .or_else(|| ctx.enabled("switch").then(|| switch::candidate(&ctx, game)).flatten())
            .or_else(|| ctx.enabled("recomp").then(|| recomp::candidate(&ctx, game)).flatten())
            .or_else(|| ctx.enabled("emudeck").then(|| emudeck::candidates(&ctx, game).into_iter().next()).flatten())
            .or_else(|| ctx.enabled("pc").then(|| pc::candidate(&ctx, game)).flatten());
        if let Some(mut src) = found {
            src.potential = true;
            out.push((game.id.clone(), src));
        }
    }
    out
}

fn custom_sources(ctx: &ScanContext) -> Vec<DetectedSource> {
    ctx.config
        .custom
        .iter()
        .map(|c| {
            let mut roots = RootMap::new();
            roots.insert("<custom>".into(), c.path.clone());
            let pattern = match &c.pattern {
                Some(p) if !p.trim().is_empty() => format!("<custom>/{}", p.trim_start_matches('/')),
                _ => "<custom>".into(),
            };
            DetectedSource {
                id: source_id(&["custom", &c.id]),
                identity: GameIdentity {
                    keys: vec![format!("custom:{}", c.id), crate::names::title_key(&c.system, &c.title)],
                    title: c.title.clone(),
                    system: c.system.clone(),
                    steam_appid: None,
                    title_is_guess: false,
                },
                kind: "custom".into(),
                label: "Custom folder".into(),
                display_root: c.path.display().to_string(),
                roots,
                patterns: vec![pattern],
                case_insensitive: cfg!(windows),
                default_mode: SyncMode::Sync,
                potential: !c.path.exists(),
                format: None,
            }
        })
        .collect()
}

// ---- shared root builders -------------------------------------------------

/// Operating system name as used by Ludusavi (`windows`, `linux`, `mac`).
pub fn native_os() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    }
}

/// Root tokens of the machine itself.
pub fn native_roots(home: &Path) -> RootMap {
    let mut r = RootMap::new();
    r.insert("<home>".into(), home.to_path_buf());
    if cfg!(windows) {
        let env = |k: &str, d: &str| std::env::var(k).map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(d));
        r.insert("<winAppData>".into(), dirs::config_dir().unwrap_or_else(|| home.join("AppData/Roaming")));
        r.insert("<winLocalAppData>".into(), dirs::data_local_dir().unwrap_or_else(|| home.join("AppData/Local")));
        r.insert("<winLocalAppDataLow>".into(), home.join("AppData").join("LocalLow"));
        r.insert("<winDocuments>".into(), dirs::document_dir().unwrap_or_else(|| home.join("Documents")));
        r.insert("<winPublic>".into(), env("PUBLIC", "C:\\Users\\Public"));
        r.insert("<winProgramData>".into(), env("ProgramData", "C:\\ProgramData"));
        r.insert("<winDir>".into(), env("WINDIR", "C:\\Windows"));
    } else {
        r.insert("<xdgData>".into(), dirs::data_dir().unwrap_or_else(|| home.join(".local/share")));
        r.insert("<xdgConfig>".into(), dirs::config_dir().unwrap_or_else(|| home.join(".config")));
    }
    r
}

/// Root tokens inside a Wine/Proton prefix (the folder that contains `drive_c`).
pub fn wine_roots(prefix: &Path) -> RootMap {
    let drive_c = prefix.join("drive_c");
    let users = drive_c.join("users");
    let user = wine_user(&users);
    let home = users.join(&user);
    let docs = if home.join("Documents").exists() || !home.join("My Documents").exists() {
        home.join("Documents")
    } else {
        home.join("My Documents")
    };
    let mut r = RootMap::new();
    r.insert("<home>".into(), home.clone());
    r.insert("<winAppData>".into(), home.join("AppData/Roaming"));
    r.insert("<winLocalAppData>".into(), home.join("AppData/Local"));
    r.insert("<winLocalAppDataLow>".into(), home.join("AppData/LocalLow"));
    r.insert("<winDocuments>".into(), docs);
    r.insert("<winPublic>".into(), users.join("Public"));
    r.insert("<winProgramData>".into(), drive_c.join("ProgramData"));
    r.insert("<winDir>".into(), drive_c.join("windows"));
    r
}

fn wine_user(users: &Path) -> String {
    if users.join("steamuser").is_dir() {
        return "steamuser".into();
    }
    if let Ok(u) = std::env::var("USER") {
        if users.join(&u).is_dir() {
            return u;
        }
    }
    std::fs::read_dir(users)
        .ok()
        .and_then(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .find(|n| n != "Public" && n != "root")
        })
        .unwrap_or_else(|| "steamuser".into())
}

pub fn is_wine_prefix(dir: &Path) -> bool {
    dir.join("drive_c").is_dir() && dir.join("system.reg").is_file()
}

/// Turns a Ludusavi path into a canonical pattern for a context, or `None` if it
/// does not apply (wrong OS, unknown install folder, registry, …).
pub struct PathCtx<'a> {
    pub os: &'a str,
    pub roots: &'a RootMap,
    pub steam_id: Option<u32>,
    /// Folder name of the installed game (`<game>`), if known.
    pub install_dir_name: Option<&'a str>,
}

pub fn convert_ludusavi(path: &LudusaviPath, ctx: &PathCtx) -> Option<String> {
    if !path.os.is_empty() && !path.os.iter().any(|o| o == ctx.os || (ctx.os == "windows" && o == "dos")) {
        return None;
    }
    let mut p = path.p.replace('\\', "/");
    if p.contains("<reg") {
        return None;
    }
    let has_base = ctx.roots.contains_key("<base>");
    if p.starts_with("<root>/<game>") {
        if !has_base {
            return None;
        }
        p = p.replacen("<root>/<game>", "<base>", 1);
    }
    if p.contains("<root>") || (p.contains("<base>") && !has_base) {
        return None;
    }
    if p.contains("<game>") {
        p = p.replace("<game>", ctx.install_dir_name?);
    }
    if p.contains("<storeGameId>") {
        p = p.replace("<storeGameId>", &ctx.steam_id?.to_string());
    }
    p = p.replace("<storeUserId>", "*").replace("<osUserName>", "*");
    let (token, rest) = fsglob::split_token(&p)?;
    if !ctx.roots.contains_key(token) || rest.contains('<') {
        return None;
    }
    // Never sync a whole well-known folder (bad manifest entries would otherwise grab all of Documents).
    if rest.trim_matches(['/', '*']).is_empty() {
        return None;
    }
    Some(p)
}

pub fn ludusavi_patterns(paths: &[LudusaviPath], ctx: &PathCtx) -> Vec<String> {
    let mut out: Vec<String> = paths.iter().filter_map(|p| convert_ludusavi(p, ctx)).collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_ludusavi_paths() {
        let mut roots = RootMap::new();
        roots.insert("<winAppData>".into(), PathBuf::from("/x"));
        roots.insert("<home>".into(), PathBuf::from("/h"));
        let ctx = PathCtx { os: "windows", roots: &roots, steam_id: Some(10), install_dir_name: None };
        let lp = |p: &str, os: &[&str]| LudusaviPath { p: p.into(), os: os.iter().map(|s| s.to_string()).collect() };
        assert_eq!(convert_ludusavi(&lp("<winAppData>/Game/<storeUserId>", &[]), &ctx), Some("<winAppData>/Game/*".into()));
        assert_eq!(convert_ludusavi(&lp("<winAppData>/Game", &["linux"]), &ctx), None);
        assert_eq!(convert_ludusavi(&lp("<base>/save", &[]), &ctx), None);
        assert_eq!(convert_ludusavi(&lp("<xdgData>/Game", &[]), &ctx), None);
        assert_eq!(convert_ludusavi(&lp("<winAppData>/*", &[]), &ctx), None);
        assert_eq!(convert_ludusavi(&lp("<root>/userdata/<storeUserId>/<storeGameId>/remote", &[]), &ctx), None);
    }
}
