//! Covers from the RecompLauncher catalog: a 600×900 cover of the original game for each of its
//! ~2300 PC ports and recomps (Switch, N64, SNES, PlayStation, Xbox 360, …), found by the game's
//! title and system. The catalog is public; the server reads it once a week.

use crate::state::Shared;
use anyhow::Result;
use savesync_core::names::normalize_title;
use savesync_core::now_ms;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

const DEFAULT_URL: &str = "https://recomplauncher.com/pc-catalog.json";
const WEEK_MS: i64 = 7 * 24 * 3600 * 1000;

/// Game (system + normalised title) → cover address.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Covers {
    pub by_game: HashMap<String, String>,
    pub fetched_at: i64,
}

fn url() -> String {
    std::env::var("SAVESYNC_RECOMP_CATALOG_URL").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| DEFAULT_URL.into())
}

/// The catalog's systems in SaveSync's names.
fn system(origin: &str) -> &str {
    match origin {
        "ps1" => "psx",
        "ds" => "nds",
        "genesis" => "md",
        "switch2" => "switch",
        o => o,
    }
}

fn key(system: &str, title: &str) -> String {
    format!("{system}:{}", normalize_title(title))
}

/// Builds the index from the catalog, with the same picture the website shows on the game's card:
/// the port it recommends for the game ("pick"), else the most downloaded one; its project cover
/// (often the box art) when it has one, else its cover.
pub fn index(catalog: &[u8]) -> Result<Covers> {
    #[derive(Deserialize)]
    struct Catalog {
        apps: Vec<App>,
        #[serde(default)]
        titles: Vec<Title>,
    }
    #[derive(Deserialize)]
    struct App {
        id: String,
        #[serde(default)]
        game: Option<String>,
        #[serde(default)]
        origin: Option<String>,
        #[serde(default)]
        cover: Option<String>,
        #[serde(default)]
        project_cover: Option<String>,
        #[serde(default)]
        downloads: Option<u64>,
    }
    #[derive(Deserialize)]
    struct Title {
        name: String,
        origin: String,
        #[serde(default)]
        pick: Option<String>,
    }
    let c: Catalog = serde_json::from_slice(catalog)?;
    let picks: HashMap<String, String> = c
        .titles
        .iter()
        .filter_map(|t| Some((key(system(&t.origin), &t.name), t.pick.as_deref()?.strip_prefix("pc:")?.to_string())))
        .collect();
    // Per game: (picked by the website, downloads, picture).
    let mut best: HashMap<String, (bool, u64, String)> = HashMap::new();
    for a in c.apps {
        let (Some(game), Some(origin)) = (a.game, a.origin) else { continue };
        let Some(picture) = [a.project_cover, a.cover].into_iter().flatten().find(|u| u.starts_with("https://")) else { continue };
        if game.trim().is_empty() {
            continue;
        }
        let k = key(system(&origin), &game);
        let rank = (picks.get(&k) == Some(&a.id), a.downloads.unwrap_or(0));
        if best.get(&k).is_none_or(|(p, n, _)| rank > (*p, *n)) {
            best.insert(k, (rank.0, rank.1, picture));
        }
    }
    Ok(Covers { by_game: best.into_iter().map(|(k, (_, _, u))| (k, u)).collect(), fetched_at: now_ms() })
}

/// The cover address for a game, when the catalog has one.
pub fn cover(state: &Shared, system: &str, title: &str) -> Option<String> {
    state.catalog.read().unwrap().as_ref()?.by_game.get(&key(system, title)).cloned()
}

fn cache_file(state: &Shared) -> std::path::PathBuf {
    state.cfg.data.join("cache").join("recomp-covers.json")
}

/// Loads the cached index, then keeps it fresh (once a week).
pub async fn run(state: Shared) {
    if let Ok(bytes) = tokio::fs::read(cache_file(&state)).await {
        if let Ok(c) = serde_json::from_slice::<Covers>(&bytes) {
            *state.catalog.write().unwrap() = Some(c);
        }
    }
    loop {
        let age = state.catalog.read().unwrap().as_ref().map(|c| now_ms() - c.fetched_at);
        let mut wait = Duration::from_secs(24 * 3600);
        if state.cfg.metadata && age.is_none_or(|a| a > WEEK_MS) {
            match fetch(&state).await {
                Ok(c) => {
                    tracing::info!("RecompLauncher catalog ready ({} games with covers)", c.by_game.len());
                    let _ = tokio::fs::create_dir_all(state.cfg.data.join("cache")).await;
                    if let Ok(json) = serde_json::to_vec(&c) {
                        let _ = tokio::fs::write(cache_file(&state), json).await;
                    }
                    *state.catalog.write().unwrap() = Some(c);
                    // New covers for games that have none yet, or only one cut from other art.
                    let _ = state.meta_tx.send(crate::meta::RECHECK_COVERS.into());
                }
                Err(e) => {
                    tracing::warn!("RecompLauncher catalog download failed: {e:#}");
                    wait = Duration::from_secs(3600);
                }
            }
        }
        tokio::time::sleep(wait).await;
    }
}

async fn fetch(state: &Shared) -> Result<Covers> {
    let bytes = state.http.get(url()).timeout(Duration::from_secs(120)).send().await?.error_for_status()?.bytes().await?;
    tokio::task::spawn_blocking(move || index(&bytes)).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_cover_by_title_and_system() {
        let json = br#"{"apps": [
            {"id": "zelda64recomp", "game": "The Legend of Zelda: Majora's Mask", "origin": "n64",
             "cover": "https://recompstore.com/mm.jpg", "downloads": 400000},
            {"id": "other-mm", "game": "The Legend of Zelda: Majora's Mask", "origin": "n64",
             "cover": "https://recompstore.com/mm-fan.jpg", "downloads": 10},
            {"id": "odysseyrecomp", "game": "Super Mario Odyssey", "origin": "switch",
             "cover": "https://recompstore.com/smo-a.jpg", "downloads": 90000},
            {"id": "super-odyssey-pc-recomp", "game": "Super Mario Odyssey", "origin": "switch",
             "cover": "https://recompstore.com/smo-art.jpg", "project_cover": "https://recompstore.com/smo-box.jpg", "downloads": 70000},
            {"id": "x", "game": "Crash Bandicoot", "origin": "ps1", "cover": "https://recompstore.com/crash.jpg"},
            {"id": "y", "game": "No Cover", "origin": "snes"},
            {"id": "z", "game": "Plain http", "origin": "snes", "cover": "http://example.com/x.jpg"}
        ], "titles": [
            {"id": "smo", "name": "Super Mario Odyssey", "origin": "switch", "pick": "pc:super-odyssey-pc-recomp"}
        ]}"#;
        let c = index(json).unwrap();
        // The ROM's name and the store's name are the same game; the most downloaded port wins.
        assert_eq!(c.by_game.get(&key("n64", "Legend of Zelda, The - Majora's Mask (USA)")).unwrap(), "https://recompstore.com/mm.jpg");
        assert_eq!(c.by_game.get(&key("psx", "Crash Bandicoot")).unwrap(), "https://recompstore.com/crash.jpg");
        // The website's pick, with its project cover (the box art), as on recomplauncher.com.
        assert_eq!(c.by_game.get(&key("switch", "Super Mario Odyssey")).unwrap(), "https://recompstore.com/smo-box.jpg");
        // Another system is another game.
        assert!(!c.by_game.contains_key(&key("snes", "The Legend of Zelda: Majora's Mask")));
        assert_eq!(c.by_game.len(), 3);
    }
}
