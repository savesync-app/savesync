//! EmuDeck keeps the saves of the emulators it sets up in `Emulation/saves/<emulator>/<folder>`,
//! mostly as links to the emulator's own folders, on SteamOS, other Linux and Windows. Its
//! settings say where `Emulation` is (the home folder, an SD card, another drive).
//!
//! The Switch emulators and RetroArch go to their own adapters, so their saves get the same paths
//! as in a normal install. The other emulators are found here: one game per save where the save
//! says which game it is (`PARAM.SFO`, a Wii banner, the name of the ROM), else one entry per
//! emulator. Save states are left out, as everywhere in SaveSync.
//!
//! Which folder holds what comes from EmuDeck's own scripts (`linkToSaveFolder`, `*_setupSaves`):
//! github.com/dragoonDorise/EmuDeck and github.com/EmuDeck/emudeck-we.

use super::{source_id, DetectedSource, ScanContext};
use crate::fsglob::RootMap;
use crate::model::{Game, GameIdentity, SyncMode};
use crate::names::{clean_rom_title, title_key};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct EmuDeck {
    /// `Emulation/saves`
    pub saves: PathBuf,
}

/// How the saves in a folder tell their game.
#[derive(Clone, Copy)]
enum Kind {
    /// One file (or a few, `slot_suffix`: `<name>_1.mcd`) per game, named after the game or ROM.
    Files { exts: &'static [&'static str], slot_suffix: bool },
    /// Sony save folders: the first 9 characters are the game's ID, `PARAM.SFO` has its title.
    /// `nested`: one more folder level per user (shadPS4).
    Sony { nested: bool },
    /// Dolphin's `Wii` folder: `title/<type>/<game id>/data`, the title in `banner.bin`.
    Wii,
    /// A 3DS SD card: `Nintendo 3DS/<id0>/<id1>/title/00040000/<title id>/data`.
    Ctr,
    /// Xenia's `content`: `<profile>/<title id>/00000001`.
    Xenia,
    /// The whole folder as one entry.
    Whole { title: &'static str },
}

struct Emu {
    /// The folder names under `saves/` (they changed over time, and Windows capitalises some).
    names: &'static [&'static str],
    folder: &'static str,
    token: &'static str,
    label: &'static str,
    system: &'static str,
    kind: Kind,
}

const EMUS: &[Emu] = &[
    Emu { names: &["duckstation"], folder: "saves", token: "<duckstation>", label: "DuckStation", system: "psx",
        kind: Kind::Files { exts: &["mcd"], slot_suffix: true } },
    Emu { names: &["pcsx2"], folder: "saves", token: "<pcsx2>", label: "PCSX2", system: "ps2",
        kind: Kind::Whole { title: "PlayStation 2 memory cards" } },
    Emu { names: &["ppsspp"], folder: "saves", token: "<ppsspp>", label: "PPSSPP", system: "psp", kind: Kind::Sony { nested: false } },
    Emu { names: &["rpcs3"], folder: "saves", token: "<rpcs3>", label: "RPCS3", system: "ps3", kind: Kind::Sony { nested: false } },
    Emu { names: &["Vita3K"], folder: "saves", token: "<vita3k>", label: "Vita3K", system: "vita", kind: Kind::Sony { nested: false } },
    Emu { names: &["shadps4"], folder: "saves", token: "<shadps4>", label: "shadPS4", system: "ps4", kind: Kind::Sony { nested: true } },
    Emu { names: &["dolphin"], folder: "Wii", token: "<dolphinWii>", label: "Dolphin", system: "wii", kind: Kind::Wii },
    Emu { names: &["dolphin"], folder: "GC", token: "<dolphinGC>", label: "Dolphin", system: "gc",
        kind: Kind::Whole { title: "GameCube memory cards" } },
    Emu { names: &["primehack"], folder: "Wii", token: "<primehackWii>", label: "PrimeHack", system: "wii", kind: Kind::Wii },
    Emu { names: &["azahar", "lime3ds", "citra"], folder: "saves", token: "<azahar>", label: "Azahar", system: "3ds", kind: Kind::Ctr },
    Emu { names: &["xenia"], folder: "saves", token: "<xenia>", label: "Xenia", system: "x360", kind: Kind::Xenia },
    Emu { names: &["melonds"], folder: "saves", token: "<melonds>", label: "melonDS", system: "nds",
        kind: Kind::Files { exts: &["sav", "dsv"], slot_suffix: false } },
    Emu { names: &["mgba"], folder: "saves", token: "<mgba>", label: "mGBA", system: "gba",
        kind: Kind::Files { exts: &["sav"], slot_suffix: false } },
    Emu { names: &["RMG"], folder: "saves", token: "<rmg>", label: "RMG", system: "n64",
        kind: Kind::Files { exts: &["eep", "sra", "fla", "mpk"], slot_suffix: false } },
    Emu { names: &["flycast"], folder: "saves", token: "<flycast>", label: "Flycast", system: "dc",
        kind: Kind::Whole { title: "Dreamcast VMUs" } },
    Emu { names: &["scummvm"], folder: "saves", token: "<scummvm>", label: "ScummVM", system: "pc",
        kind: Kind::Whole { title: "ScummVM saves" } },
    Emu { names: &["mame"], folder: "saves", token: "<mame>", label: "MAME", system: "retro", kind: Kind::Whole { title: "MAME saves" } },
];

/// The root tokens of this adapter: each is one emulator's save folder.
pub fn tokens() -> impl Iterator<Item = &'static str> {
    EMUS.iter().map(|e| e.token)
}

/// The Switch emulators: their name under `saves/`, and whether it is Ryujinx.
const SWITCH: &[(&str, bool)] =
    &[("yuzu", false), ("citron", false), ("eden", false), ("suyu", false), ("sudachi", false), ("torzu", false), ("ryujinx", true)];

impl EmuDeck {
    /// `saves/<emulator>/<folder>` as the real folder it links to. Case does not count: Windows
    /// writes `RetroArch`, Linux `retroarch`.
    pub fn folder(&self, emulator: &str, folder: &str) -> Option<PathBuf> {
        let dir = child(&child(&self.saves, emulator)?, folder)?;
        std::fs::canonicalize(dir).ok().filter(|d| d.is_dir())
    }

    /// RetroArch's save folder, for the RetroArch adapter.
    pub fn retroarch_saves(&self) -> Option<PathBuf> {
        self.folder("retroarch", "saves")
    }

    /// The Switch emulators' data folders (the one with `nand`, or Ryujinx's with `bis`), with
    /// the emulator's name, for the Switch adapter. EmuDeck keeps them under `Emulation/storage`
    /// or the emulator's own folder.
    pub fn switch_bases(&self) -> Vec<(&'static str, PathBuf, bool)> {
        let mut out = Vec::new();
        for (name, ryujinx) in SWITCH {
            // saves/<emu>/saves → …/nand/user/save (or …/bis/user/save)
            if let Some(save) = self.folder(name, "saves") {
                if let Some(base) = save.parent().and_then(Path::parent).and_then(Path::parent) {
                    out.push((*name, base.to_path_buf(), *ryujinx));
                }
            }
        }
        out
    }
}

fn child(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
    })
}

/// A path from EmuDeck's settings: `savesPath=~/Emulation/saves` (Linux) or
/// `$savesPath="D:\Emulation\saves"` (Windows). None for a value only PowerShell could work out.
fn setting(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    for line in text.lines() {
        let line = line.trim().trim_start_matches('$');
        let Some(value) = line.strip_prefix(key).and_then(|r| r.trim_start().strip_prefix('=')) else { continue };
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'');
        let value = if let Some(rest) = value.strip_prefix("~/").or_else(|| value.strip_prefix("$HOME/")) {
            home.join(rest)
        } else if value.contains(['$', '+', '(']) || value.is_empty() {
            continue;
        } else {
            PathBuf::from(value)
        };
        return Some(value);
    }
    None
}

/// Where EmuDeck is on this machine: a folder set by hand (`extra`), its settings, then the usual
/// places.
pub fn find(home: &Path, extra: &[PathBuf]) -> Option<EmuDeck> {
    if let Some(saves) = extra.iter().find_map(|d| saves_in(d)) {
        return Some(EmuDeck { saves });
    }
    let mut candidates = Vec::new();
    let settings = if cfg!(windows) {
        dirs::config_dir().map(|d| d.join("EmuDeck").join("settings.ps1"))
    } else {
        Some(home.join("emudeck").join("settings.sh"))
    };
    if let Some(text) = settings.and_then(|p| std::fs::read_to_string(p).ok()) {
        candidates.extend(setting(&text, "savesPath", home));
        candidates.extend(setting(&text, "emulationPath", home).map(|p| p.join("saves")));
    }
    candidates.push(home.join("Emulation").join("saves"));
    if cfg!(windows) {
        candidates.extend(('C'..='Z').map(|d| PathBuf::from(format!("{d}:\\Emulation\\saves"))));
    } else {
        // An SD card or another drive: /run/media/<card>/… or /run/media/<user>/<card>/…
        for dir in [PathBuf::from("/run/media"), PathBuf::from("/media")] {
            for a in subdirs(&dir) {
                candidates.push(a.join("Emulation/saves"));
                candidates.extend(subdirs(&a).into_iter().map(|b| b.join("Emulation/saves")));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_dir()).map(|saves| EmuDeck { saves })
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn glob_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '{' | '}') {
            out.push('[');
            out.push(c);
            out.push(']');
        } else {
            out.push(c);
        }
    }
    out
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

// ---- reading the saves -------------------------------------------------------------------------

/// The text fields of a Sony `PARAM.SFO` (PSP, PS3, Vita, PS4).
pub fn sfo_strings(data: &[u8]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let u32_at = |o: usize| data.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let u16_at = |o: usize| data.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    if data.get(0..4) != Some(b"\0PSF") {
        return out;
    }
    let (Some(keys), Some(values), Some(count)) = (u32_at(8), u32_at(12), u32_at(16)) else { return out };
    for i in 0..count.min(256) {
        let e = 20 + i * 16;
        let (Some(key_off), Some(fmt), Some(len), Some(val_off)) = (u16_at(e), u16_at(e + 2), u32_at(e + 4), u32_at(e + 12)) else { break };
        if fmt != 0x0204 && fmt != 0x0004 {
            continue;
        }
        let Some(key) = data.get(keys + key_off..).and_then(|k| k.split(|b| *b == 0).next()) else { continue };
        let Some(val) = data.get(values + val_off..values + val_off + len) else { continue };
        let val = val.split(|b| *b == 0).next().unwrap_or_default();
        out.insert(String::from_utf8_lossy(key).into_owned(), String::from_utf8_lossy(val).into_owned());
    }
    out
}

/// A game's title from a Sony save folder: `PARAM.SFO` there or in `sce_sys`, also one folder down.
fn sony_title(dir: &Path) -> Option<String> {
    let mut places = vec![dir.to_path_buf()];
    places.extend(subdirs(dir));
    for place in places {
        for file in ["PARAM.SFO", "param.sfo", "sce_sys/param.sfo", "sce_sys/PARAM.SFO"] {
            let Ok(data) = std::fs::read(place.join(file)) else { continue };
            let sfo = sfo_strings(&data);
            if let Some(t) = sfo.get("MAINTITLE").or_else(|| sfo.get("TITLE")).map(|t| tidy(t)).filter(|t| !t.is_empty()) {
                return Some(t);
            }
        }
    }
    None
}

/// The title in a Wii save's `banner.bin` (UTF-16, big endian, at 0x20).
pub fn wii_banner_title(data: &[u8]) -> Option<String> {
    if data.get(0..4) != Some(b"WIBN") {
        return None;
    }
    let raw = data.get(0x20..0x60)?;
    let units: Vec<u16> = raw.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
    Some(tidy(&String::from_utf16_lossy(&units))).filter(|t| !t.is_empty())
}

fn tidy(t: &str) -> String {
    t.replace(['\n', '\r'], " ").replace(['™', '®'], "").split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---- one game ----------------------------------------------------------------------------------

/// One game in one emulator's folder: what makes its files, and what it is called.
struct Found {
    /// Stable within the emulator: the file name, the game ID, …
    id: String,
    patterns: Vec<String>,
    title: String,
    guess: bool,
    /// Extra keys that say which game it is on other devices and in other emulators.
    keys: Vec<String>,
}

/// The key that names this exact save in this emulator, so another device can place it.
fn place_key(emu: &Emu, id: &str) -> String {
    format!("emudeck:{}:{id}", emu.token.trim_matches(['<', '>']))
}

fn found_for(emu: &Emu, root: &Path, id: &str) -> Option<Found> {
    let t = emu.token;
    match emu.kind {
        Kind::Files { exts, slot_suffix } => {
            let escaped = glob_escape(id);
            let patterns = exts
                .iter()
                .map(|ext| if slot_suffix { format!("{t}/{escaped}_[0-9].{ext}") } else { format!("{t}/{escaped}.{ext}") })
                .collect();
            let title = clean_rom_title(id);
            Some(Found { id: id.into(), patterns, keys: vec![title_key(emu.system, &title)], title, guess: false })
        }
        Kind::Sony { nested } => {
            let pattern = if nested { format!("{t}/*/{id}/**") } else { format!("{t}/{id}*/**") };
            let dirs: Vec<PathBuf> = if nested {
                subdirs(root).into_iter().map(|u| u.join(id)).filter(|d| d.is_dir()).collect()
            } else {
                subdirs(root).into_iter().filter(|d| d.file_name().is_some_and(|n| n.to_string_lossy().starts_with(id))).collect()
            };
            let title = dirs.iter().find_map(|d| sony_title(d));
            let mut keys = vec![format!("{}:{id}", emu.system)];
            keys.extend(title.as_deref().map(|t| title_key(emu.system, t)));
            let guess = title.is_none();
            Some(Found { id: id.into(), patterns: vec![pattern], title: title.unwrap_or_else(|| id.into()), guess, keys })
        }
        Kind::Wii => {
            let (kind, game) = id.split_once('/')?;
            let banner = root.join("title").join(kind).join(game).join("data").join("banner.bin");
            let title = std::fs::read(banner).ok().and_then(|b| wii_banner_title(&b));
            let code: String = (0..4).filter_map(|i| u8::from_str_radix(game.get(i * 2..i * 2 + 2)?, 16).ok()).map(char::from).collect();
            let code = if code.len() == 4 && code.chars().all(|c| c.is_ascii_alphanumeric()) { code } else { game.to_uppercase() };
            let mut keys = vec![format!("wii:{code}")];
            keys.extend(title.as_deref().map(|t| title_key("wii", t)));
            let guess = title.is_none();
            Some(Found {
                id: id.into(),
                patterns: vec![format!("{t}/title/{kind}/{game}/data/**")],
                title: title.unwrap_or_else(|| format!("Wii {code}")),
                guess,
                keys,
            })
        }
        Kind::Ctr => {
            let tid = format!("00040000{}", id.to_uppercase());
            Some(Found {
                id: id.into(),
                patterns: vec![format!("{t}/Nintendo 3DS/*/*/title/00040000/{id}/data/**")],
                title: format!("3DS {tid}"),
                guess: true,
                keys: vec![format!("3ds:{tid}")],
            })
        }
        Kind::Xenia => {
            let tid = id.to_uppercase();
            Some(Found {
                id: id.into(),
                patterns: vec![format!("{t}/*/{id}/00000001/**")],
                title: format!("Xbox 360 {tid}"),
                guess: true,
                keys: vec![format!("x360:{tid}")],
            })
        }
        Kind::Whole { title } => {
            Some(Found { id: "all".into(), patterns: vec![t.into()], title: title.into(), guess: false, keys: Vec::new() })
        }
    }
}

/// The games that have a save in this emulator's folder, by their id.
fn ids_in(emu: &Emu, root: &Path) -> Vec<String> {
    let mut ids: Vec<String> = match emu.kind {
        Kind::Files { exts, slot_suffix } => names(root)
            .into_iter()
            .filter_map(|n| {
                let (stem, ext) = n.rsplit_once('.')?;
                if !exts.iter().any(|e| e.eq_ignore_ascii_case(ext)) || !root.join(&n).is_file() {
                    return None;
                }
                if !slot_suffix {
                    return Some(stem.to_string());
                }
                // DuckStation: "<title>_1.mcd"; the shared cards hold many games, see below.
                let (title, slot) = stem.rsplit_once('_')?;
                (slot.len() == 1 && slot.chars().all(|c| c.is_ascii_digit()) && !title.eq_ignore_ascii_case("shared_card"))
                    .then(|| title.to_string())
            })
            .collect(),
        Kind::Sony { nested: false } => names(root)
            .into_iter()
            .filter(|n| root.join(n).is_dir())
            .filter_map(|n| n.get(..9).filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric())).map(str::to_string))
            .collect(),
        Kind::Sony { nested: true } => subdirs(root)
            .iter()
            .flat_map(|user| names(user).into_iter().filter(|n| user.join(n).is_dir()))
            .collect(),
        Kind::Wii => ["00010000", "00010001", "00010004"]
            .iter()
            .flat_map(|kind| {
                let dir = root.join("title").join(kind);
                names(&dir)
                    .into_iter()
                    .filter(move |g| is_hex(g, 8) && dir.join(g).join("data").is_dir())
                    .map(move |g| format!("{kind}/{g}"))
            })
            .collect(),
        Kind::Ctr => subdirs(&root.join("Nintendo 3DS"))
            .iter()
            .flat_map(|id0| subdirs(id0))
            .flat_map(|id1| {
                let dir = id1.join("title").join("00040000");
                names(&dir).into_iter().filter(move |t| is_hex(t, 8) && dir.join(t).join("data").is_dir())
            })
            .collect(),
        Kind::Xenia => subdirs(root)
            .iter()
            .flat_map(|profile| {
                let profile = profile.clone();
                names(&profile).into_iter().filter(move |t| is_hex(t, 8) && profile.join(t).join("00000001").is_dir())
            })
            .collect(),
        Kind::Whole { .. } => {
            let has_files = walkdir::WalkDir::new(root).max_depth(6).into_iter().flatten().any(|e| e.file_type().is_file());
            if has_files { vec!["all".into()] } else { Vec::new() }
        }
    };
    ids.sort();
    ids.dedup();
    ids
}

/// The `saves` folder of an EmuDeck `Emulation` folder, or the folder itself when it is one.
pub fn saves_in(dir: &Path) -> Option<PathBuf> {
    let saves = dir.join("saves");
    if saves.is_dir() {
        return Some(saves);
    }
    let deck = EmuDeck { saves: dir.to_path_buf() };
    let used = !present(&deck).is_empty() || deck.retroarch_saves().is_some() || !deck.switch_bases().is_empty();
    used.then(|| dir.to_path_buf())
}

/// An emulator's id in the config and the app: its first folder name, in small letters.
fn emu_id(emu: &Emu) -> String {
    emu.names[0].to_ascii_lowercase()
}

/// The emulators EmuDeck sets up: (id, name, system). Dolphin is one, for Wii and GameCube.
pub fn emulators() -> Vec<(String, &'static str, &'static str)> {
    let mut out: Vec<(String, &'static str, &'static str)> = Vec::new();
    for e in EMUS {
        if !out.iter().any(|(id, _, _)| *id == emu_id(e)) {
            out.push((emu_id(e), e.label, e.system));
        }
    }
    out
}

/// The emulator a source belongs to, from its label.
pub fn emulator_of(label: &str) -> Option<String> {
    let label = label.strip_prefix("EmuDeck · ").unwrap_or(label);
    EMUS.iter().find(|e| e.label == label).map(emu_id)
}

/// Where an emulator keeps its saves in a folder set by hand: its subfolder (`Wii`, `GC`,
/// `saves`) when there is one, else the folder itself for a plain `saves` folder.
fn root_in(emu: &Emu, dir: &Path) -> Option<PathBuf> {
    match child(dir, emu.folder).filter(|d| d.is_dir()) {
        Some(d) => Some(d),
        None => (emu.folder == "saves" && dir.is_dir()).then(|| dir.to_path_buf()),
    }
}

/// Whether `dir`, set by hand, holds the saves of the emulator `id`.
pub fn looks_right(id: &str, dir: &Path) -> bool {
    EMUS.iter().filter(|e| emu_id(e) == id).any(|e| root_in(e, dir).is_some())
}

/// A place with saves of one emulator: the folder and whether EmuDeck made it.
type Place = (&'static Emu, PathBuf, bool);

/// The emulators that are on: their folders set by hand, then EmuDeck's.
fn places(ctx: &ScanContext) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    for e in EMUS.iter().filter(|e| ctx.enabled(&emu_id(e))) {
        out.extend(ctx.config.app_dirs(&emu_id(e)).iter().filter_map(|d| root_in(e, d)).map(|root| (e, root, false)));
    }
    if let Some(deck) = &ctx.emudeck {
        out.extend(present(deck).into_iter().filter(|(e, _)| ctx.enabled(&emu_id(e))).map(|(e, root)| (e, root, true)));
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|(e, root, _)| seen.insert((e.token, std::fs::canonicalize(root).unwrap_or(root.clone()))));
    out
}

/// Where each emulator's saves are here: (id, folder).
pub fn found(ctx: &ScanContext) -> Vec<(String, PathBuf)> {
    places(ctx).into_iter().map(|(e, root, _)| (emu_id(e), root)).collect()
}

fn source(emu: &Emu, root: &Path, found: Found, potential: bool, deck: bool) -> DetectedSource {
    let mut keys = vec![place_key(emu, &found.id)];
    keys.extend(found.keys.into_iter().filter(|k| !k.is_empty()));
    let mut seen = std::collections::HashSet::new();
    keys.retain(|k| seen.insert(k.clone()));
    let mut roots = RootMap::new();
    roots.insert(emu.token.into(), root.to_path_buf());
    DetectedSource {
        id: source_id(&["emudeck", emu.token, &root.to_string_lossy(), &found.id]),
        identity: GameIdentity { keys, title: found.title, system: emu.system.into(), steam_appid: None, title_is_guess: found.guess },
        kind: "emudeck".into(),
        label: if deck { format!("EmuDeck · {}", emu.label) } else { emu.label.to_string() },
        display_root: root.display().to_string(),
        roots,
        patterns: found.patterns,
        case_insensitive: cfg!(windows),
        default_mode: SyncMode::Sync,
        potential,
        format: None,
    }
}

/// The emulators' folders that are there, with the real path.
fn present(deck: &EmuDeck) -> Vec<(&'static Emu, PathBuf)> {
    EMUS.iter().filter_map(|e| e.names.iter().find_map(|n| deck.folder(n, e.folder)).map(|root| (e, root))).collect()
}

fn deck_places(deck: &EmuDeck) -> Vec<Place> {
    present(deck).into_iter().map(|(e, root)| (e, root, true)).collect()
}

pub fn scan(ctx: &ScanContext) -> Vec<DetectedSource> {
    scan_places(&places(ctx))
}

pub fn scan_deck(deck: &EmuDeck) -> Vec<DetectedSource> {
    scan_places(&deck_places(deck))
}

fn scan_places(places: &[Place]) -> Vec<DetectedSource> {
    let mut out = Vec::new();
    for (emu, root, deck) in places {
        for id in ids_in(emu, root) {
            if let Some(found) = found_for(emu, root, &id) {
                out.push(source(emu, root, found, false, *deck));
            }
        }
    }
    out
}

/// A game another device has, which this device can take into an emulator that is here.
pub fn candidates(ctx: &ScanContext, game: &Game) -> Vec<DetectedSource> {
    candidates_at(&places(ctx), game)
}

pub fn candidates_in(deck: &EmuDeck, game: &Game) -> Vec<DetectedSource> {
    candidates_at(&deck_places(deck), game)
}

fn candidates_at(places: &[Place], game: &Game) -> Vec<DetectedSource> {
    let mut out = Vec::new();
    for (emu, root, deck) in places {
        let prefix = place_key(emu, "");
        for key in &game.keys {
            let Some(id) = key.strip_prefix(&prefix) else { continue };
            // Whole folders are there once the emulator ran. A key never makes a path that leaves
            // the folder or a pattern wider than one game: an ID is letters, digits and `/`.
            let safe = match emu.kind {
                Kind::Whole { .. } => false,
                Kind::Files { .. } => !id.contains(['/', '\\', '\0']) && id != "." && id != "..",
                _ => id.split('/').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric())),
            };
            if id.is_empty() || !safe {
                continue;
            }
            if let Some(mut found) = found_for(emu, root, id) {
                found.title = game.title.clone();
                found.keys = game.keys.clone();
                out.push(source(emu, root, found, true, *deck));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
