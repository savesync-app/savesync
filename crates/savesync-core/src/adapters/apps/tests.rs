use super::*;

fn tmp() -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("savesync-apps-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn prefix(dir: &Path) {
    std::fs::create_dir_all(dir.join("drive_c")).unwrap();
    std::fs::write(dir.join("system.reg"), "").unwrap();
}

#[test]
fn folders_set_by_hand_land_where_the_adapters_read_them() {
    let mut c = AgentConfig::default();
    let d = PathBuf::from("/x");
    for id in ["hydra", "retroarch", "wine", "eden", "duckstation"] {
        add_dir(&mut c, id, d.clone());
        add_dir(&mut c, id, d.clone());
    }
    assert_eq!(c.library_dirs["hydra"], [d.clone()]);
    assert_eq!(c.retroarch_dirs, [d.clone()]);
    assert_eq!(c.extra_prefixes, [d.clone()]);
    assert_eq!(c.app_dirs("eden"), [d.clone()]);
    assert_eq!(added(&c, "duckstation"), [d.clone()]);
    for id in ["hydra", "retroarch", "wine", "eden", "duckstation"] {
        remove_dir(&mut c, id, &d);
        assert!(added(&c, id).is_empty(), "{id}");
    }
    assert!(c.app_dirs.is_empty() && c.library_dirs.is_empty());
}

#[test]
fn on_and_off() {
    let mut c = AgentConfig::default();
    set_enabled(&mut c, "eden", false);
    set_enabled(&mut c, "eden", false);
    assert_eq!(c.disabled_adapters, ["eden"]);
    assert!(!c.enabled("eden"));
    set_enabled(&mut c, "eden", true);
    assert!(c.enabled("eden"));
    // Turned off as a whole by an older config: on again with the emulator.
    c.disabled_adapters = vec!["switch".into()];
    set_enabled(&mut c, "ryujinx", true);
    assert!(c.disabled_adapters.is_empty());
}

#[test]
fn which_folder_looks_right() {
    let dir = tmp();
    std::fs::create_dir_all(dir.join("eden/nand")).unwrap();
    std::fs::create_dir_all(dir.join("ryujinx/bis")).unwrap();
    std::fs::create_dir_all(dir.join("Steam/steamapps")).unwrap();
    std::fs::create_dir_all(dir.join("Emulation/saves/duckstation/saves")).unwrap();
    std::fs::create_dir_all(dir.join("Dolphin/Wii")).unwrap();
    prefix(&dir.join("Lutris/game/prefix"));
    assert!(looks_right("eden", &dir.join("eden")));
    assert!(!looks_right("eden", &dir.join("ryujinx")));
    assert!(looks_right("ryujinx", &dir.join("ryujinx")));
    assert!(looks_right("steam", &dir.join("Steam")));
    assert!(!looks_right("steam", &dir));
    assert!(looks_right("emudeck", &dir.join("Emulation")));
    assert!(looks_right("emudeck", &dir.join("Emulation/saves")));
    assert!(!looks_right("emudeck", &dir.join("eden")));
    assert!(looks_right("dolphin", &dir.join("Dolphin")));
    assert!(!looks_right("dolphin", &dir.join("eden")));
    assert!(looks_right("lutris", &dir.join("Lutris")));
    assert!(!looks_right("lutris", &dir.join("eden")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn every_launcher_and_emulator_is_listed_with_its_folders() {
    let dir = tmp();
    std::fs::create_dir_all(dir.join("eden/nand")).unwrap();
    let mut c = AgentConfig::default();
    add_dir(&mut c, "eden", dir.join("eden"));
    add_dir(&mut c, "ryujinx", dir.join("nothing"));
    set_enabled(&mut c, "hydra", false);
    let apps = list(&c);
    let app = |id: &str| apps.iter().find(|a| a.id == id).unwrap_or_else(|| panic!("{id} missing"));
    for id in ["steam", "hydra", "ankergames", "heroic", "lutris", "bottles", "wine", "retroarch", "eden", "ryujinx", "duckstation", "dolphin", "emudeck", "recomp"] {
        app(id);
    }
    assert_eq!(app("eden").added, [(dir.join("eden"), true)]);
    assert!(app("eden").found.iter().all(|f| !f.starts_with(&dir)), "a folder set by hand is not found twice");
    assert!(app("eden").is_here() && app("eden").enabled);
    assert_eq!(app("ryujinx").added, [(dir.join("nothing"), false)]);
    assert!(!app("hydra").enabled);
    assert_eq!(app("dolphin").system.as_deref(), Some("wii"));
    assert!(!app("recomp").can_add);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn saves_are_counted_per_launcher_and_emulator() {
    let n = counts([
        ("steam", "Steam"),
        ("steam-cloud", "Steam Cloud"),
        ("eden", "Eden"),
        ("wine", "Hydra"),
        ("pc", "Hydra (Lutris)"),
        ("wine", "Lutris"),
        ("hydra", "Hydra"),
        ("emudeck", "EmuDeck · DuckStation"),
        ("emudeck", "DuckStation"),
        ("pc", "PC"),
        ("custom", "Folder"),
    ]);
    assert_eq!(n["steam"], 2);
    assert_eq!(n["eden"], 1);
    assert_eq!(n["hydra"], 3);
    assert_eq!(n["lutris"], 1);
    assert_eq!(n["duckstation"], 2);
    assert_eq!(n["emudeck"], 1);
    assert_eq!(n.len(), 6);
}
