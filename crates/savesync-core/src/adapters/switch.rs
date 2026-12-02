//! Nintendo Switch / Switch 2 emulators.
//!
//! All yuzu descendants (Eden, Lichii, Eglantine, Citron, Sudachi, Suyu, Torzu, yuzu)
//! store a game's save in `nand/user/save/0000000000000000/<user>/<TitleID>/`.
//! Ryujinx keeps the same save contents in `bis/user/save/<index>/0/`. Because
//! the *contents* are identical, all of them map to the canonical root `<save>`,
//! so a game played in Eden on the PC and in Lichii or Ryujinx on the Deck shares one save.

use super::{source_id, DetectedSource, ScanContext};
use crate::fsglob::RootMap;
use crate::model::{Game, GameIdentity, SyncMode};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// (kind, label, data folder name)
pub const YUZU_FAMILY: &[(&str, &str, &str)] = &[
    ("eden", "Eden", "eden"),
    ("lichii", "Lichii", "lichii"),
    ("eglantine", "Eglantine", "eglantine"),
    ("citron", "Citron", "citron"),
    ("sudachi", "Sudachi", "sudachi"),
    ("suyu", "Suyu", "suyu"),
    ("torzu", "Torzu", "torzu"),
    ("yuzu", "yuzu", "yuzu"),
];

#[derive(Debug, Clone)]
struct EmuInstall {
    kind: String,
    label: String,
    /// Folder that contains `nand` (yuzu family) or `bis` (Ryujinx).
    base: PathBuf,
    ryujinx: bool,
}

fn glob_dirs(parent: &Path, child: &str) -> Vec<PathBuf> {
    std::fs::read_dir(parent)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path().join(child)).filter(|p| p.is_dir()).collect())
        .unwrap_or_default()
}

fn find_installs(ctx: &ScanContext) -> Vec<EmuInstall> {
    let home = &ctx.home;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |kind: &str, label: &str, base: PathBuf, ryujinx: bool, out: &mut Vec<EmuInstall>| {
        let marker = if ryujinx { base.join("bis") } else { base.join("nand") };
        if !marker.is_dir() || !ctx.enabled(kind) {
            return;
        }
        let canon = std::fs::canonicalize(&base).unwrap_or(base);
        if seen.insert(canon.clone()) {
            out.push(EmuInstall { kind: kind.into(), label: label.into(), base: canon, ryujinx });
        }
    };

    // Folders set by hand first, so they keep the emulator's name.
    for (kind, label, _) in YUZU_FAMILY {
        for b in ctx.config.app_dirs(kind) {
            push(kind, label, b.clone(), false, &mut out);
        }
    }
    for b in ctx.config.app_dirs("ryujinx") {
        push("ryujinx", "Ryujinx", b.clone(), true, &mut out);
    }

    for (kind, label, dir) in YUZU_FAMILY {
        let mut bases = Vec::new();
        if let Some(d) = dirs::data_dir() {
            bases.push(d.join(dir));
        }
        if let Some(d) = dirs::config_dir() {
            bases.push(d.join(dir));
        }
        bases.push(home.join(".local/share").join(dir));
        bases.push(home.join("Emulation/storage").join(dir));
        bases.extend(glob_dirs(Path::new("/run/media"), &format!("Emulation/storage/{dir}")));
        bases.extend(glob_dirs(&home.join(".var/app"), &format!("data/{dir}")));
        for b in bases {
            push(kind, label, b, false, &mut out);
        }
    }

    let mut ryu = Vec::new();
    if let Some(d) = dirs::config_dir() {
        ryu.push(d.join("Ryujinx"));
    }
    ryu.push(home.join(".var/app/org.ryujinx.Ryujinx/config/Ryujinx"));
    ryu.push(home.join(".var/app/io.github.ryubing.Ryujinx/config/Ryujinx"));
    ryu.push(home.join("Emulation/storage/ryujinx"));
    for b in ryu {
        push("ryujinx", "Ryujinx", b, true, &mut out);
    }

    // Set up by EmuDeck, maybe on an SD card or another drive.
    if let Some(deck) = &ctx.emudeck {
        for (name, base, ryujinx) in deck.switch_bases() {
            match YUZU_FAMILY.iter().find(|(_, _, dir)| *dir == name) {
                Some((kind, label, _)) => push(kind, label, base, false, &mut out),
                None if ryujinx => push("ryujinx", "Ryujinx", base, true, &mut out),
                None => {}
            }
        }
    }

    for extra in &ctx.config.emulator_dirs {
        push("yuzu-compatible", "Switch emulator", extra.clone(), false, &mut out);
        push("ryujinx", "Ryujinx", extra.clone(), true, &mut out);
    }
    out
}

/// Every Switch emulator here: (kind, the folder with `nand` or `bis`).
pub fn found(ctx: &ScanContext) -> Vec<(String, PathBuf)> {
    find_installs(ctx).into_iter().map(|e| (e.kind, e.base)).collect()
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn identity(title_id: &str) -> GameIdentity {
    let tid = title_id.to_uppercase();
    GameIdentity {
        keys: vec![format!("switch:{tid}")],
        title: format!("Switch title {tid}"),
        system: "switch".into(),
        steam_appid: None,
        title_is_guess: true,
    }
}

fn source(emu: &EmuInstall, title_id: &str, token: &str, dir: PathBuf, potential: bool) -> DetectedSource {
    let mut roots = RootMap::new();
    roots.insert(token.into(), dir.clone());
    DetectedSource {
        id: source_id(&[&emu.kind, &emu.base.to_string_lossy(), &title_id.to_uppercase(), token]),
        identity: identity(title_id),
        kind: emu.kind.clone(),
        label: emu.label.clone(),
        display_root: dir.display().to_string(),
        roots,
        patterns: vec![token.into()],
        case_insensitive: false,
        default_mode: SyncMode::Sync,
        potential,
        format: None,
    }
}

/// `nand/user/save/0000000000000000/<user>/` folders, the most used profile first.
fn yuzu_user_dirs(emu: &EmuInstall) -> Vec<(String, PathBuf)> {
    let root = emu.base.join("nand/user/save/0000000000000000");
    let mut users: Vec<(String, PathBuf, usize)> = std::fs::read_dir(&root)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let count = std::fs::read_dir(e.path()).map(|r| r.count()).unwrap_or(0);
                    (name, e.path(), count)
                })
                .filter(|(n, _, _)| is_hex(n, 32))
                .collect()
        })
        .unwrap_or_default();
    users.sort_by(|a, b| b.2.cmp(&a.2));
    users.into_iter().map(|(n, p, _)| (n, p)).collect()
}

const ZERO_USER: &str = "00000000000000000000000000000000";

pub fn scan(ctx: &ScanContext) -> Vec<DetectedSource> {
    let mut out = Vec::new();
    for emu in find_installs(ctx) {
        if emu.ryujinx {
            out.extend(scan_ryujinx(&emu));
            continue;
        }
        // Only the main profile syncs; device saves (zero user) use their own token.
        let users = yuzu_user_dirs(&emu);
        let main = users.iter().find(|(n, _)| n != ZERO_USER);
        let device = users.iter().find(|(n, _)| n == ZERO_USER);
        for (token, user) in [("<save>", main), ("<deviceSave>", device)] {
            let Some((_, dir)) = user else { continue };
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            for e in rd.filter_map(|e| e.ok()) {
                let tid = e.file_name().to_string_lossy().into_owned();
                if !is_hex(&tid, 16) || !e.path().is_dir() || tid.starts_with("0100000000000") {
                    continue;
                }
                out.push(source(&emu, &tid, token, e.path(), false));
            }
        }
    }
    out
}

/// Ryujinx stores saves under numbered folders; `ExtraData0` tells which game
/// (program id, little endian, at offset 0) and which kind of save (offset 0x20).
fn scan_ryujinx(emu: &EmuInstall) -> Vec<DetectedSource> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(emu.base.join("bis/user/save")) else { return out };
    for e in rd.filter_map(|e| e.ok()) {
        let dir = e.path();
        let Ok(extra) = std::fs::read(dir.join("ExtraData0")) else { continue };
        if extra.len() < 0x21 {
            continue;
        }
        let program = u64::from_le_bytes(extra[0..8].try_into().unwrap());
        let kind = extra[0x20];
        let token = match kind {
            1 => "<save>",
            3 => "<deviceSave>",
            _ => continue,
        };
        if program == 0 || !dir.join("0").is_dir() {
            continue;
        }
        let tid = format!("{program:016X}");
        out.push(source(emu, &tid, token, dir.join("0"), false));
    }
    out
}

/// A Switch game from another device can be restored into the main profile of
/// any yuzu-family emulator here (Ryujinx needs the game to be started once).
pub fn candidate(ctx: &ScanContext, game: &Game) -> Option<DetectedSource> {
    let tid = game.keys.iter().find_map(|k| k.strip_prefix("switch:"))?;
    if !is_hex(tid, 16) {
        return None;
    }
    // Prefer the emulator used most recently.
    let mut installs: Vec<EmuInstall> = find_installs(ctx).into_iter().filter(|e| !e.ryujinx).collect();
    installs.sort_by_key(|e| std::cmp::Reverse(std::fs::metadata(e.base.join("nand")).and_then(|m| m.modified()).ok()));
    for emu in installs {
        let users = yuzu_user_dirs(&emu);
        if let Some((_, dir)) = users.iter().find(|(n, _)| n != ZERO_USER) {
            return Some(source(&emu, tid, "<save>", dir.join(tid.to_uppercase()), true));
        }
    }
    None
}
