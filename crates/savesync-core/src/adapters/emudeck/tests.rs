use super::*;
use crate::fsglob;

/// A `PARAM.SFO` with these text fields, as Sony's format has it.
fn sfo(fields: &[(&str, &str)]) -> Vec<u8> {
    let mut keys = Vec::new();
    let mut values = Vec::new();
    let mut index = Vec::new();
    for (k, v) in fields {
        let (key_off, val_off) = (keys.len() as u16, values.len() as u32);
        keys.extend_from_slice(k.as_bytes());
        keys.push(0);
        let mut val = v.as_bytes().to_vec();
        val.push(0);
        let len = val.len() as u32;
        val.resize(val.len().next_multiple_of(4), 0);
        values.extend_from_slice(&val);
        index.extend_from_slice(&key_off.to_le_bytes());
        index.extend_from_slice(&0x0204u16.to_le_bytes());
        index.extend_from_slice(&len.to_le_bytes());
        index.extend_from_slice(&(val.len() as u32).to_le_bytes());
        index.extend_from_slice(&val_off.to_le_bytes());
    }
    let key_start = 20 + index.len() as u32;
    let mut out = b"\0PSF".to_vec();
    out.extend_from_slice(&0x0101u32.to_le_bytes());
    out.extend_from_slice(&key_start.to_le_bytes());
    out.extend_from_slice(&(key_start + keys.len() as u32).to_le_bytes());
    out.extend_from_slice(&(fields.len() as u32).to_le_bytes());
    out.extend(index);
    out.extend(keys);
    out.extend(values);
    out
}

fn banner(title: &str) -> Vec<u8> {
    let mut b = b"WIBN".to_vec();
    b.resize(0x20, 0);
    for u in title.encode_utf16() {
        b.extend_from_slice(&u.to_be_bytes());
    }
    b.resize(0xF0A0, 0);
    b
}

fn write(path: &Path, data: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

/// Links `saves/<emu>/<folder>` to `target`, as EmuDeck's `linkToSaveFolder` does.
fn link(saves: &Path, emu: &str, folder: &str, target: &Path) {
    std::fs::create_dir_all(target).unwrap();
    std::fs::create_dir_all(saves.join(emu)).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, saves.join(emu).join(folder)).unwrap();
}

/// EmuDeck on an SD card, as its settings name it, with a save in each kind of emulator.
fn fake_emudeck() -> (PathBuf, PathBuf) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("savesync-emudeck-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let home = dir.join("home");
    let emulation = dir.join("sdcard/Emulation");
    let saves = emulation.join("saves");
    write(&home.join("emudeck/settings.sh"), format!("#!/bin/bash\nemulationPath=\"{}\"\nsavesPath={}\n", emulation.display(), saves.display()).as_bytes());

    // Saves written right into Emulation/saves.
    write(&saves.join("duckstation/saves/Final Fantasy VII_1.mcd"), b"ff7");
    write(&saves.join("duckstation/saves/Final Fantasy VII_2.mcd"), b"ff7 card 2");
    write(&saves.join("duckstation/saves/shared_card_1.mcd"), b"shared");
    write(&saves.join("pcsx2/saves/Mcd001.ps2"), b"ps2 card");
    write(&saves.join("melonds/saves/Pokemon - Platinum Version (USA).sav"), b"dp");
    std::fs::create_dir_all(saves.join("dolphin/GC")).unwrap();

    // Linked ones, as in the emulators' own folders.
    let psp = home.join(".var/app/org.ppsspp.PPSSPP/config/ppsspp/PSP/SAVEDATA");
    link(&saves, "ppsspp", "saves", &psp);
    write(&psp.join("ULUS10041DATA00/PARAM.SFO"), &sfo(&[("SAVEDATA_TITLE", "Slot 1"), ("TITLE", "Daxter")]));
    write(&psp.join("ULUS10041SAVE01/DATA.BIN"), b"daxter");
    write(&psp.join("ULES00151OPTIONS/DATA.BIN"), b"no title");

    let wii = home.join(".var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu/Wii");
    link(&saves, "dolphin", "Wii", &wii);
    write(&wii.join("title/00010000/52534245/data/banner.bin"), &banner("Super Smash Bros. Brawl"));
    write(&wii.join("title/00010000/52534245/data/sbb.dat"), b"brawl");
    write(&wii.join("shared2/sys/SYSCONF"), b"not a save");

    let sdmc = emulation.join("storage/azahar/sdmc");
    link(&saves, "azahar", "saves", &sdmc);
    write(&sdmc.join("Nintendo 3DS/0000000000000000000000000000000a/0000000000000000000000000000000b/title/00040000/00030700/data/00000001/main"), b"mk7");

    let content = emulation.join("roms/xbox360/content");
    link(&saves, "xenia", "saves", &content);
    write(&content.join("E030000012345678/534507D4/00000001/SAVE/data"), b"unleashed");

    let vita = emulation.join("storage/Vita3K/ux0/user/00/savedata");
    link(&saves, "Vita3K", "saves", &vita);
    write(&vita.join("PCSE00001/sce_sys/param.sfo"), &sfo(&[("TITLE", "Persona 4 Golden")]));
    write(&vita.join("PCSE00001/SAVEDATA/slot0"), b"p4g");

    // Switch and RetroArch: for their own adapters.
    let yuzu = emulation.join("storage/yuzu/nand/user/save");
    link(&saves, "yuzu", "saves", &yuzu);
    let ra = home.join(".var/app/org.libretro.RetroArch/config/retroarch/saves");
    link(&saves, "retroarch", "saves", &ra);
    (dir, home)
}

#[cfg(unix)]
#[test]
fn emudeck_is_found_where_its_settings_say() {
    let (dir, home) = fake_emudeck();
    let deck = find(&home, &[]).expect("found");
    assert_eq!(deck.saves, dir.join("sdcard/Emulation/saves"));
    // The Switch emulator's folder with `nand`, and RetroArch's saves, through the links.
    let bases = deck.switch_bases();
    assert_eq!(bases.len(), 1);
    assert_eq!((bases[0].0, bases[0].2), ("yuzu", false));
    assert_eq!(bases[0].1, std::fs::canonicalize(dir.join("sdcard/Emulation/storage/yuzu")).unwrap());
    assert!(deck.retroarch_saves().is_some_and(|p| p.ends_with("retroarch/saves")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_of_both_editions_are_read() {
    let home = Path::new("/home/deck");
    assert_eq!(setting("savesPath=~/Emulation/saves\n", "savesPath", home), Some(home.join("Emulation/saves")));
    assert_eq!(setting("emulationPath=\"/run/media/deck/SD/Emulation\"", "emulationPath", home), Some("/run/media/deck/SD/Emulation".into()));
    assert_eq!(setting("$savesPath=\"D:\\Emulation\\saves\"", "savesPath", home), Some("D:\\Emulation\\saves".into()));
    // Only PowerShell could work this one out: the usual places are tried instead.
    assert_eq!(setting("$savesPath=$testdrive.ToString() + \":\\Emulation\\saves\"", "savesPath", home), None);
    assert_eq!(setting("savesPathOld=/x\n", "savesPath", home), None);
}

#[test]
fn titles_come_from_param_sfo_and_wii_banners() {
    let s = sfo_strings(&sfo(&[("CATEGORY", "MS"), ("TITLE", "Daxter")]));
    assert_eq!(s.get("TITLE").map(String::as_str), Some("Daxter"));
    assert!(sfo_strings(b"not an sfo").is_empty());
    assert_eq!(wii_banner_title(&banner("Super Mario Galaxy")).as_deref(), Some("Super Mario Galaxy"));
    assert_eq!(wii_banner_title(b"nope"), None);
}

#[cfg(unix)]
#[test]
fn every_emulator_gives_one_game_per_save() {
    let (dir, home) = fake_emudeck();
    let deck = find(&home, &[]).unwrap();
    let mut found: Vec<(String, String, String)> = scan_deck(&deck)
        .into_iter()
        .map(|s| (s.label.clone(), s.identity.title.clone(), s.identity.system.clone()))
        .collect();
    found.sort();
    let want: Vec<(String, String, String)> = [
        ("EmuDeck · Azahar", "3DS 0004000000030700", "3ds"),
        ("EmuDeck · Dolphin", "Super Smash Bros. Brawl", "wii"),
        ("EmuDeck · DuckStation", "Final Fantasy VII", "psx"),
        ("EmuDeck · PCSX2", "PlayStation 2 memory cards", "ps2"),
        ("EmuDeck · PPSSPP", "Daxter", "psp"),
        ("EmuDeck · PPSSPP", "ULES00151", "psp"),
        ("EmuDeck · Vita3K", "Persona 4 Golden", "vita"),
        ("EmuDeck · Xenia", "Xbox 360 534507D4", "x360"),
        ("EmuDeck · melonDS", "Pokemon: Platinum Version", "nds"),
    ]
    .iter()
    .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
    .collect();
    assert_eq!(found, want, "no entry for DuckStation's shared card or Dolphin's empty GC folder");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn a_game_holds_only_its_own_files() {
    let (dir, home) = fake_emudeck();
    let deck = find(&home, &[]).unwrap();
    let sources = scan_deck(&deck);
    let files = |title: &str| -> Vec<String> {
        let s = sources.iter().find(|s| s.identity.title == title).unwrap();
        fsglob::collect(&s.roots, &s.patterns, false).unwrap().into_iter().map(|f| f.canonical).collect()
    };
    assert_eq!(files("Final Fantasy VII"), ["<duckstation>/Final Fantasy VII_1.mcd", "<duckstation>/Final Fantasy VII_2.mcd"]);
    assert_eq!(files("Daxter"), ["<ppsspp>/ULUS10041DATA00/PARAM.SFO", "<ppsspp>/ULUS10041SAVE01/DATA.BIN"]);
    assert_eq!(files("Super Smash Bros. Brawl"), ["<dolphinWii>/title/00010000/52534245/data/banner.bin", "<dolphinWii>/title/00010000/52534245/data/sbb.dat"]);
    // Keys that find the same game on other devices and in other emulators.
    let daxter = sources.iter().find(|s| s.identity.title == "Daxter").unwrap();
    assert!(daxter.identity.keys.contains(&"psp:ULUS10041".to_string()));
    assert!(daxter.identity.keys.contains(&title_key("psp", "Daxter")));
    let ff7 = sources.iter().find(|s| s.identity.title == "Final Fantasy VII").unwrap();
    assert!(ff7.identity.keys.contains(&title_key("psx", "Final Fantasy VII")), "the same key as RetroArch gives it");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn another_device_can_take_a_save_it_does_not_have_yet() {
    let (dir, home) = fake_emudeck();
    let deck = find(&home, &[]).unwrap();
    let game = |keys: &[&str]| Game {
        id: "g".into(),
        title: "Crash Bandicoot".into(),
        system: "psx".into(),
        keys: keys.iter().map(|k| k.to_string()).collect(),
        steam_appid: None,
        head: Some("h".into()),
        head_size: 0,
        head_files: 0,
        created_at: 0,
        updated_at: 0,
        snapshot_count: 1,
        cover: None,
        retention: None,
        sources: Vec::new(),
        last_device: None,
    };
    let c = candidates_in(&deck, &game(&["emudeck:duckstation:Crash Bandicoot", "title:psx:crash bandicoot"]));
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].patterns, ["<duckstation>/Crash Bandicoot_[0-9].mcd"]);
    assert!(c[0].potential && c[0].identity.title == "Crash Bandicoot");
    assert!(fsglob::collect(&c[0].roots, &c[0].patterns, false).unwrap().is_empty(), "nothing of another game");
    // A key never widens to a whole folder or leaves it.
    for bad in ["emudeck:ppsspp:*", "emudeck:ppsspp:../x", "emudeck:duckstation:../../etc/passwd", "emudeck:pcsx2:all"] {
        assert!(candidates_in(&deck, &game(&[bad])).is_empty(), "{bad}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A context with this config and EmuDeck at `deck`, nothing else.
fn context<'a>(config: &'a crate::config::AgentConfig, deck: Option<EmuDeck>) -> ScanContext<'a> {
    ScanContext {
        config,
        home: PathBuf::from("/nonexistent"),
        index: None,
        steam: vec![],
        claimed: vec![],
        emudeck: deck,
        launchers: Default::default(),
    }
}

/// Without EmuDeck: DuckStation's own folder set by hand, Dolphin's user folder with `Wii`.
#[cfg(unix)]
#[test]
fn emulators_in_folders_set_by_hand() {
    let (dir, _) = fake_emudeck();
    let mut config = crate::config::AgentConfig::default();
    crate::adapters::apps::add_dir(&mut config, "duckstation", dir.join("sdcard/Emulation/saves/duckstation/saves"));
    crate::adapters::apps::add_dir(&mut config, "dolphin", dir.join("home/.var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu"));
    let mut found: Vec<(String, String)> = scan(&context(&config, None)).into_iter().map(|s| (s.label, s.identity.title)).collect();
    found.sort();
    let found: Vec<(&str, &str)> = found.iter().map(|(l, t)| (l.as_str(), t.as_str())).collect();
    assert_eq!(found, [("Dolphin", "Super Smash Bros. Brawl"), ("DuckStation", "Final Fantasy VII")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn an_emulator_that_is_off_is_left_out() {
    let (dir, home) = fake_emudeck();
    let mut config = crate::config::AgentConfig::default();
    crate::adapters::apps::set_enabled(&mut config, "duckstation", false);
    let sources = scan(&context(&config, find(&home, &[])));
    assert!(!sources.is_empty());
    assert!(sources.iter().all(|s| !s.label.contains("DuckStation")));
    let _ = std::fs::remove_dir_all(dir);
}
