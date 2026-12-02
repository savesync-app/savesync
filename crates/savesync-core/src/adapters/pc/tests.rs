use super::*;
use crate::adapters::launchers::{Found, ANKER, HYDRA};
use crate::config::AgentConfig;
use crate::ludusavi::{LudusaviIndex, LudusaviPath};

fn tmp() -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("savesync-pc-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn write(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"x").unwrap();
}

fn entry(name: &str, steam: u32, install: &str) -> LudusaviGame {
    LudusaviGame {
        name: name.into(),
        steam: Some(steam),
        install: vec![install.into()],
        cloud_steam: false,
        files: vec![LudusaviPath { p: "<base>/saves".into(), os: vec![] }],
    }
}

/// Saves inside the game's folder, below the folder the launcher made: found and named after
/// the launcher, with no library folder set up.
#[test]
fn saves_in_folders_the_launchers_made() {
    let dir = tmp();
    // Hydra: the repack's folder, the game one folder down, its executable known.
    let hydra = dir.join("Downloads/Deltarune-SteamRIP.com");
    write(&hydra.join("Deltarune/DELTARUNE.exe"));
    write(&hydra.join("Deltarune/saves/slot1"));
    // AnkerGames: the executable it remembers is not there, the game is one folder down.
    let anker = dir.join("Anker/Hades-Repack");
    write(&anker.join("Hades/saves/Profile1.sav"));

    let index = LudusaviIndex { fetched_at: 0, games: vec![entry("DELTARUNE", 1671210, "Deltarune"), entry("Hades", 1145360, "Hades")] };
    let config = AgentConfig::default();
    let mut launchers = Found::default();
    launchers.games.push(LauncherGame {
        launcher: HYDRA,
        title: "DELTARUNE".into(),
        steam: Some(1671210),
        exe: Some(hydra.join("Deltarune/DELTARUNE.exe")),
        root: hydra.clone(),
    });
    launchers.games.push(LauncherGame { launcher: ANKER, title: "Hades".into(), steam: None, exe: Some(anker.join("Hades.exe")), root: anker.clone() });
    let ctx = ScanContext { config: &config, home: dir.join("home"), index: Some(index.lookup()), steam: vec![], claimed: vec![], emudeck: None, launchers };

    let found = scan(&ctx);
    let at = |kind: &str| found.iter().find(|s| s.kind == kind).unwrap_or_else(|| panic!("no {kind} source"));
    assert_eq!((at("hydra").label.as_str(), at("hydra").display_root.clone()), ("Hydra", hydra.join("Deltarune").display().to_string()));
    assert_eq!((at("ankergames").label.as_str(), at("ankergames").display_root.clone()), ("AnkerGames", anker.join("Hades").display().to_string()));
    let _ = std::fs::remove_dir_all(dir);
}
