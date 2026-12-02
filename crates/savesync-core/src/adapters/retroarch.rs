//! RetroArch save RAM (`.srm` and friends). One game per ROM name. With
//! "sort saves by core" enabled, the core folder tells us the system, which lets
//! an N64 save merge with the matching recomp (same title + system).

use super::{source_id, DetectedSource, ScanContext};
use crate::fsglob::RootMap;
use crate::model::{GameIdentity, SyncMode};
use crate::names::{clean_rom_title, system_from_core, title_key};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const SAVE_EXTS: &[&str] = &["srm", "sav", "sra", "eep", "fla", "mpk", "dsv", "mcd", "mcr", "rtc"];

/// RetroArch's `saves` folders here: the ones set by hand, then the usual places.
pub fn save_dirs(ctx: &ScanContext) -> Vec<PathBuf> {
    let home = &ctx.home;
    let mut v = ctx.config.retroarch_dirs.clone();
    // Set up by EmuDeck, maybe on an SD card or another drive.
    v.extend(ctx.emudeck.as_ref().and_then(|d| d.retroarch_saves()));
    if let Some(c) = dirs::config_dir() {
        v.push(c.join("retroarch/saves"));
        v.push(c.join("RetroArch/saves"));
    }
    v.push(home.join(".var/app/org.libretro.RetroArch/config/retroarch/saves"));
    v.push(home.join("Emulation/saves/retroarch/saves"));
    v.push(home.join("snap/retroarch/current/.config/retroarch/saves"));
    if cfg!(windows) {
        v.push(PathBuf::from("C:\\RetroArch-Win64\\saves"));
        v.push(PathBuf::from("C:\\RetroArch\\saves"));
    }
    for install in &ctx.steam {
        for lib in &install.libraries {
            v.push(lib.join("steamapps/common/RetroArch/saves"));
        }
    }
    let mut seen = HashSet::new();
    v.retain(|p| p.is_dir() && seen.insert(std::fs::canonicalize(p).unwrap_or(p.clone())));
    v
}

pub fn scan(ctx: &ScanContext) -> Vec<DetectedSource> {
    let mut out = Vec::new();
    for dir in save_dirs(ctx) {
        // (subfolder, rom stem) -> present
        let mut games: BTreeMap<(String, String), ()> = BTreeMap::new();
        collect_saves(&dir, "", &mut games);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()) {
                let sub = e.file_name().to_string_lossy().into_owned();
                collect_saves(&e.path(), &sub, &mut games);
            }
        }
        for (sub, stem) in games.into_keys() {
            // An N64 .srm has its own size, so it is known as N64 also without "sort by core".
            let srm = dir.join(&sub).join(format!("{stem}.srm"));
            let n64_srm = std::fs::metadata(&srm).is_ok_and(|m| m.len() == crate::convert::SRM_SIZE as u64);
            let system = system_from_core(&sub).or(n64_srm.then_some("n64")).unwrap_or("retro");
            let title = clean_rom_title(&stem);
            let prefix = if sub.is_empty() { "<retroarch>".to_string() } else { format!("<retroarch>/{sub}") };
            let escaped = glob_escape(&stem);
            let patterns = SAVE_EXTS.iter().map(|ext| format!("{prefix}/{escaped}.{ext}")).collect();
            let mut roots = RootMap::new();
            roots.insert("<retroarch>".into(), dir.clone());
            out.push(DetectedSource {
                id: source_id(&["retroarch", &dir.to_string_lossy(), &sub, &stem]),
                identity: GameIdentity {
                    keys: vec![format!("retroarch:{}", title_key(system, &title)), title_key(system, &title)],
                    title,
                    system: system.into(),
                    steam_appid: None,
                    title_is_guess: false,
                },
                kind: "retroarch".into(),
                label: if sub.is_empty() { "RetroArch".into() } else { format!("RetroArch · {sub}") },
                display_root: dir.join(&sub).display().to_string(),
                roots,
                patterns,
                case_insensitive: cfg!(windows),
                default_mode: SyncMode::Sync,
                potential: false,
                format: (system == "n64" && n64_srm).then_some(crate::convert::SaveFormat::N64Srm),
            });
        }
    }
    out
}

fn collect_saves(dir: &Path, sub: &str, games: &mut BTreeMap<(String, String), ()>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !SAVE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        if let Some(stem) = p.file_stem() {
            games.insert((sub.to_string(), stem.to_string_lossy().into_owned()), ());
        }
    }
}

fn glob_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '*' | '?' | '[' | ']' | '{' | '}' => {
                out.push('[');
                out.push(c);
                out.push(']');
            }
            c => out.push(c),
        }
    }
    out
}
