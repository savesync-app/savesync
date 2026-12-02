use super::*;
use serde_json::json;

fn db(entries: &[(&str, Value)]) -> HashMap<Vec<u8>, Vec<u8>> {
    entries.iter().map(|(k, v)| (k.as_bytes().to_vec(), serde_json::to_vec(v).unwrap())).collect()
}

fn game(found: &Found, title: &str) -> LauncherGame {
    found.games.iter().find(|g| g.title == title).cloned().unwrap_or_else(|| panic!("{title} not found"))
}

/// Records as Hydra writes them (`src/types/level.types.ts`).
#[test]
fn hydra_games_folders_and_prefixes() {
    let data = Path::new("/home/me/.config/hydralauncher");
    let db = db(&[
        ("userPreferences", json!({"downloadsPath": null, "optionalDownloadsPaths": ["/mnt/games"], "downloadDirectories": [{"path": "~/More", "createdAt": "", "source": "manual"}]})),
        ("!downloads!steam:1671210", json!({"shop": "steam", "objectId": "1671210", "downloadPath": "/mnt/games", "folderName": "Deltarune-SteamRIP.com", "progress": 1})),
        ("!games!steam:1671210", json!({"title": "DELTARUNE", "objectId": "1671210", "shop": "steam", "isDeleted": false,
            "executablePath": "/mnt/games/Deltarune-SteamRIP.com/Deltarune/DELTARUNE.exe"})),
        ("!games!custom:abc", json!({"title": "Own Game", "objectId": "abc", "shop": "custom", "isDeleted": false,
            "executablePath": "/opt/own/game.exe", "winePrefixPath": "~/prefixes/own"})),
        ("!games!steam:2", json!({"title": "Gone", "objectId": "2", "shop": "steam", "isDeleted": true, "executablePath": "/x/y.exe"})),
        ("!games!steam:3", json!({"title": "Not installed", "objectId": "3", "shop": "steam", "isDeleted": false, "executablePath": null})),
    ]);
    let mut found = Found::default();
    hydra(&db, data, Path::new("/home/me"), Some("/home/me/Downloads".into()), &mut found);

    let libs: Vec<&Path> = found.libraries.iter().map(|(_, d)| d.as_path()).collect();
    assert_eq!(libs, [Path::new("/home/me/Downloads"), Path::new("/mnt/games"), Path::new("/home/me/More")]);
    assert_eq!(
        game(&found, "DELTARUNE"),
        LauncherGame {
            launcher: HYDRA,
            title: "DELTARUNE".into(),
            steam: Some(1671210),
            root: "/mnt/games/Deltarune-SteamRIP.com".into(),
            exe: Some("/mnt/games/Deltarune-SteamRIP.com/Deltarune/DELTARUNE.exe".into()),
        }
    );
    let own = game(&found, "Own Game");
    assert_eq!((own.steam, own.root.as_path()), (None, Path::new("/opt/own")));
    assert_eq!(found.games.len(), 2);
    assert!(found.prefixes.contains(&(HYDRA, data.join("wine-prefixes/1671210"))));
    assert!(found.prefixes.contains(&(HYDRA, "/home/me/prefixes/own".into())));
}

#[test]
fn hydra_download_folder_from_settings() {
    let db = db(&[("userPreferences", json!({"downloadsPath": "/data/hydra", "defaultWinePrefixPath": "/data/pfx"})),
        ("!games!steam:7", json!({"title": "Seven", "objectId": "7", "shop": "steam", "isDeleted": false, "executablePath": "/data/hydra/Seven/seven.exe"}))]);
    let mut found = Found::default();
    hydra(&db, Path::new("/cfg/hydralauncher"), Path::new("/home/me"), Some("/home/me/Downloads".into()), &mut found);
    assert_eq!(found.libraries, [(HYDRA, PathBuf::from("/data/hydra"))]);
    assert_eq!(game(&found, "Seven").root, Path::new("/data/hydra/Seven"));
    assert!(found.prefixes.contains(&(HYDRA, "/data/pfx/7".into())));
}

/// `library.json` and `preferences.json` as the AnkerGames launcher writes them.
#[test]
fn anker_games_folders_and_prefixes() {
    let library = json!({"games": {
        "hades": {"game_id": "hades", "title": "Hades", "root": "/games/Anker/Hades", "library_root": "/games/Anker",
            "launch_profiles": [{"executable": "Hades/x64/Hades.exe"}], "source": {"source": {"steam_app_id": "1145360"}}},
        "celeste": {"title": "Celeste", "root": "\\\\?\\/games/Anker/Celeste", "executable": "Celeste.exe", "steam_app_id": 504230},
        "leaving": {"title": "Leaving", "root": "/games/Anker/Leaving", "uninstalling": true},
    }});
    let prefs = json!({"library_root": "/games/Anker"});
    let mut found = Found::default();
    anker(&library, &prefs, &mut found);

    assert_eq!(found.libraries, [(ANKER, PathBuf::from("/games/Anker"))]);
    assert_eq!(
        game(&found, "Hades"),
        LauncherGame {
            launcher: ANKER,
            title: "Hades".into(),
            steam: Some(1145360),
            root: "/games/Anker/Hades".into(),
            exe: Some("/games/Anker/Hades/Hades/x64/Hades.exe".into()),
        }
    );
    let celeste = game(&found, "Celeste");
    assert_eq!((celeste.steam, celeste.root.as_path()), (Some(504230), Path::new("/games/Anker/Celeste")));
    assert_eq!(found.games.len(), 2);
    assert!(found.prefixes.contains(&(ANKER, "/games/Anker/Prefixes/hades".into())));
}

#[test]
fn nothing_installed() {
    let mut found = Found::default();
    anker(&Value::Null, &Value::Null, &mut found);
    hydra(&HashMap::new(), Path::new("/cfg/hydralauncher"), Path::new("/home/me"), None, &mut found);
    assert!(found.libraries.is_empty() && found.games.is_empty());
}
