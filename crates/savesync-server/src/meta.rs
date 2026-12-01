//! Internet lookups (all optional, disable with `SAVESYNC_METADATA=false`):
//! the Ludusavi save-location database, game names and cover art.

use crate::db;
use crate::state::{LudusaviCache, Shared};
use anyhow::{anyhow, Result};
use savesync_core::ludusavi::{build_index, LudusaviIndex};
use savesync_core::names::tidy_title;
use savesync_core::now_ms;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::{mpsc, Mutex};

const DAY_MS: i64 = 24 * 3600 * 1000;
const TITLEDB_URL: &str = "https://raw.githubusercontent.com/blawar/titledb/master/US.en.json";

fn cache_dir(state: &Shared) -> PathBuf {
    state.cfg.data.join("cache")
}

// ---- Ludusavi ------------------------------------------------------------------------

pub async fn ludusavi_loop(state: Shared) {
    let path = cache_dir(&state).join("ludusavi.json.zst");
    if let Ok(bytes) = tokio::fs::read(&path).await {
        let fetched = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()).map(system_ms).unwrap_or(0);
        install_ludusavi(&state, bytes, fetched).await;
    }
    loop {
        let age = state.ludusavi.read().unwrap().as_ref().map(|c| now_ms() - c.fetched_at);
        let mut wait = Duration::from_secs(24 * 3600);
        if state.cfg.metadata && age.map_or(true, |a| a > 7 * DAY_MS) {
            tracing::info!("downloading the Ludusavi save-location database…");
            match fetch_ludusavi(&state).await {
                Ok(bytes) => {
                    let _ = tokio::fs::create_dir_all(cache_dir(&state)).await;
                    if let Err(e) = tokio::fs::write(&path, &bytes).await {
                        tracing::warn!("could not cache the Ludusavi database: {e}");
                    }
                    install_ludusavi(&state, bytes, now_ms()).await;
                }
                Err(e) => {
                    tracing::warn!("Ludusavi database download failed: {e:#}");
                    wait = Duration::from_secs(3600);
                }
            }
        }
        tokio::time::sleep(wait).await;
    }
}

async fn fetch_ludusavi(state: &Shared) -> Result<Vec<u8>> {
    let yaml = state.http.get(&state.cfg.ludusavi_url).send().await?.error_for_status()?.bytes().await?;
    tokio::task::spawn_blocking(move || build_index(&yaml)?.to_compressed()).await?
}

async fn install_ludusavi(state: &Shared, bytes: Vec<u8>, fetched_at: i64) {
    let bytes = Arc::new(bytes);
    let b = bytes.clone();
    let games = tokio::task::spawn_blocking(move || LudusaviIndex::from_compressed(&b).map(|i| i.games.len() as u32))
        .await
        .ok()
        .and_then(|r| r.ok());
    let Some(games) = games else {
        tracing::warn!("cached Ludusavi database is unreadable, will download again");
        return;
    };
    let etag = format!("\"{}\"", &blake3::hash(&bytes).to_hex()[..20]);
    tracing::info!("save-location database ready ({games} games)");
    *state.ludusavi.write().unwrap() = Some(LudusaviCache { bytes, etag, games, fetched_at });
}

fn system_ms(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ---- covers & names ------------------------------------------------------------------

pub fn cover_path(state: &Shared, game_id: &str) -> PathBuf {
    state.cfg.data.join("covers").join(game_id)
}

pub fn sniff_image(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if data.len() > 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else if data.starts_with(b"GIF8") {
        Some("image/gif")
    } else if data.len() > 12 && &data[4..8] == b"ftyp" && (&data[8..12] == b"avif" || &data[8..12] == b"avis") {
        Some("image/avif")
    } else {
        None
    }
}

/// Keeps a cover, cut to 2:3 when it is not, so every app shows every game the same way.
pub fn save_cover(state: &Shared, game_id: &str, data: &[u8]) -> Result<i64> {
    save_cover_as(state, game_id, data, false)
}

/// A cover a lookup found. When it had to be cut to 2:3 (no portrait art anywhere yet), the
/// server tries again later, for example when the RecompLauncher catalog grows.
fn save_found_cover(state: &Shared, game_id: &str, data: &[u8]) -> Result<i64> {
    save_cover_as(state, game_id, data, true)
}

/// Next to a cover that was cut from square or wide art: look again later.
fn cut_marker(state: &Shared, game_id: &str) -> PathBuf {
    cover_path(state, game_id).with_extension("cut")
}

fn save_cover_as(state: &Shared, game_id: &str, data: &[u8], found: bool) -> Result<i64> {
    if sniff_image(data).is_none() {
        return Err(anyhow!("not a supported image (jpeg, png, webp, gif, avif)"));
    }
    let cut = crate::covers::to_two_by_three(data);
    // Square or wide art (an eShop icon, a SNES box): not a real portrait cover.
    let was_cut = !crate::covers::is_portrait(data);
    let data = cut.as_deref().unwrap_or(data);
    crate::store::write_atomic(&cover_path(state, game_id), data)?;
    // Only for covers SaveSync found: one someone uploaded stays.
    if found && was_cut {
        let _ = std::fs::write(cut_marker(state, game_id), b"");
    } else {
        let _ = std::fs::remove_file(cut_marker(state, game_id));
    }
    let version = now_ms();
    db::game_set_cover(&state.db(), game_id, Some(version))?;
    Ok(version)
}

pub async fn download_image(state: &Shared, url: &str) -> Result<Vec<u8>> {
    let resp = state.http.get(url).send().await?.error_for_status()?;
    if resp.content_length().is_some_and(|l| l > 15 * 1024 * 1024) {
        return Err(anyhow!("image too large"));
    }
    let bytes = resp.bytes().await?.to_vec();
    if sniff_image(&bytes).is_none() {
        return Err(anyhow!("not an image"));
    }
    Ok(bytes)
}

/// Bump when cover sources are added, so games without a (portrait) cover are looked up again once.
const COVER_SOURCES: &str = "3";

/// Sent on the metadata channel instead of a game id: look again at every game whose cover is
/// missing or not 2:3.
pub const RECHECK_COVERS: &str = "*recheck-covers*";

pub async fn meta_loop(state: Shared, mut rx: mpsc::UnboundedReceiver<String>) {
    // Also offline (SAVESYNC_METADATA=false): covers there are still cut to 2:3.
    if db::meta_get(&state.db(), "cover_sources").ok().flatten().as_deref() != Some(COVER_SOURCES) {
        // The RecompLauncher catalog has the best covers for consoles: wait for it a little.
        for _ in 0..(if state.cfg.metadata { 90 } else { 0 }) {
            if state.catalog.read().unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        recheck_covers(&state).await;
        let _ = db::meta_set(&state.db(), "cover_sources", COVER_SOURCES);
    }
    let mut tick = tokio::time::interval(Duration::from_secs(6 * 3600));
    loop {
        tokio::select! {
            Some(id) = rx.recv() => {
                if id == RECHECK_COVERS {
                    recheck_covers(&state).await;
                } else {
                    enrich(&state, &id, false).await;
                }
            }
            _ = tick.tick() => {
                let ids = db::games_needing_meta(&state.db(), DAY_MS).unwrap_or_default();
                for id in ids {
                    enrich(&state, &id, false).await;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
        }
    }
}

/// Games without a cover, or with one that is not 2:3 (from before covers were all portrait):
/// look for a portrait cover. When none turns up, cut the one there is to 2:3.
async fn recheck_covers(state: &Shared) {
    let games = db::games(&state.db()).unwrap_or_default();
    let mut todo = Vec::new();
    for g in &games {
        let cut = cut_marker(state, &g.id).exists();
        // Titles from before: without ™ and "Nintendo Switch 2 Edition", so they match covers.
        let tidy = tidy_title(&g.title);
        if tidy != g.title {
            let guess = db::game_title_guess(&state.db(), &g.id).unwrap_or(false);
            let _ = db::game_set_title(&state.db(), &g.id, &tidy, guess);
        }
        match std::fs::read(cover_path(state, &g.id)) {
            Ok(bytes) if crate::covers::is_two_by_three(&bytes) && !cut => {}
            Ok(_) => todo.push((g.id.clone(), true)),
            Err(_) => todo.push((g.id.clone(), false)),
        }
    }
    if todo.is_empty() {
        return;
    }
    tracing::info!("looking for portrait covers of {} game(s)", todo.len());
    for (id, has_cover) in todo {
        enrich(state, &id, has_cover).await;
        if has_cover {
            if let Ok(bytes) = std::fs::read(cover_path(state, &id)) {
                if !crate::covers::is_two_by_three(&bytes) {
                    let _ = save_cover(state, &id, &bytes);
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// Looks up a better title and a cover for a game. `force` refreshes an existing cover.
pub async fn enrich(state: &Shared, game_id: &str, force: bool) {
    if !state.cfg.metadata {
        return;
    }
    if let Err(e) = enrich_inner(state, game_id, force).await {
        tracing::debug!("metadata for {game_id}: {e:#}");
    }
    let _ = db::game_cover_tried(&state.db(), game_id);
}

async fn enrich_inner(state: &Shared, game_id: &str, force: bool) -> Result<()> {
    let (game, guess) = {
        let conn = state.db();
        let Some(g) = db::game(&conn, game_id)? else { return Ok(()) };
        let guess = db::game_title_guess(&conn, game_id)?;
        (g, guess)
    };
    let steam_id = game.steam_appid.or_else(|| game.keys.iter().find_map(|k| k.strip_prefix("steam:")?.parse().ok()));
    let switch_id = game.keys.iter().find_map(|k| k.strip_prefix("switch:")).map(|s| s.to_uppercase());
    let switch_entry = match &switch_id {
        Some(tid) => titledb_lookup(state, tid).await,
        None => None,
    };

    if guess {
        let better = match (steam_id, &switch_entry) {
            (Some(id), _) => steam_name(state, id).await.ok().map(|t| tidy_title(&t)),
            (None, Some(entry)) => Some(tidy_title(&entry.0)),
            _ => None,
        };
        if let Some(title) = better {
            db::game_set_title(&state.db(), game_id, &title, false)?;
            let _ = state.changed_tx.send(game_id.to_string());
        }
    }

    if game.cover.is_some() && !force {
        return Ok(());
    }
    // The title may just have been improved above.
    let title = db::game(&state.db(), game_id)?.map(|g| g.title).unwrap_or(game.title.clone());
    let reliable = !db::game_title_guess(&state.db(), game_id)?;
    let title = tidy_title(&title);
    let lookup = crate::covers::Lookup {
        title: &title,
        system: &game.system,
        steam_id,
        switch_icon: switch_entry.as_ref().and_then(|e| e.1.as_deref()),
        title_reliable: reliable,
    };
    match crate::covers::find(state, &lookup).await {
        Some(found) => {
            save_found_cover(state, game_id, &found.bytes)?;
            if let Some(id) = found.steam_id {
                db::game_set_steam(&state.db(), game_id, id)?;
            }
        }
        None => tracing::debug!("no cover found for {title}"),
    }
    Ok(())
}

async fn steam_name(state: &Shared, appid: u32) -> Result<String> {
    let url = format!("https://store.steampowered.com/api/appdetails?appids={appid}&filters=basic");
    let v: serde_json::Value = state.http.get(url).send().await?.error_for_status()?.json().await?;
    v.get(appid.to_string())
        .and_then(|e| e.get("data"))
        .and_then(|d| d.get("name"))
        .and_then(|n| n.as_str())
        .map(String::from)
        .ok_or_else(|| anyhow!("unknown app"))
}

pub async fn steamgriddb_cover(state: &Shared, key: &str, steam_id: Option<u32>, title: Option<&str>) -> Result<Option<String>> {
    let api = "https://www.steamgriddb.com/api/v2";
    let grids_url = match steam_id {
        Some(id) => format!("{api}/grids/steam/{id}?dimensions=600x900"),
        None => {
            let Some(title) = title else { return Ok(None) };
            let search: serde_json::Value = state
                .http
                .get(format!("{api}/search/autocomplete/{}", percent_encode(title)))
                .bearer_auth(key)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let Some(id) = search["data"].get(0).and_then(|g| g["id"].as_u64()) else { return Ok(None) };
            format!("{api}/grids/game/{id}?dimensions=600x900")
        }
    };
    let grids: serde_json::Value = state.http.get(grids_url).bearer_auth(key).send().await?.error_for_status()?.json().await?;
    Ok(grids["data"].get(0).and_then(|g| g["url"].as_str()).map(String::from))
}

pub fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

// ---- Switch title database ----------------------------------------------------------

type TitleMap = HashMap<String, (String, Option<String>)>;

struct TitleDbState {
    map: Option<Arc<TitleMap>>,
    last_attempt: i64,
}

fn titledb_state() -> &'static Mutex<TitleDbState> {
    static S: OnceLock<Mutex<TitleDbState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(TitleDbState { map: None, last_attempt: 0 }))
}

async fn titledb_lookup(state: &Shared, title_id: &str) -> Option<(String, Option<String>)> {
    let mut st = titledb_state().lock().await;
    if st.map.is_none() && now_ms() - st.last_attempt > 6 * 3600 * 1000 {
        st.last_attempt = now_ms();
        match load_titledb(state).await {
            Ok(map) => st.map = Some(Arc::new(map)),
            Err(e) => tracing::warn!("Switch title database unavailable: {e:#}"),
        }
    }
    st.map.as_ref()?.get(&title_id.to_uppercase()).cloned()
}

async fn load_titledb(state: &Shared) -> Result<TitleMap> {
    let path = cache_dir(state).join("titledb-v2.json.zst");
    let fresh = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .is_some_and(|t| now_ms() - system_ms(t) < 30 * DAY_MS);
    if fresh {
        if let Ok(bytes) = tokio::fs::read(&path).await {
            if let Ok(map) = tokio::task::spawn_blocking(move || -> Result<TitleMap> {
                Ok(serde_json::from_slice(&zstd::decode_all(bytes.as_slice())?)?)
            })
            .await?
            {
                return Ok(map);
            }
        }
    }
    tracing::info!("downloading the Switch title database (one-off, large)…");
    let raw = state.http.get(TITLEDB_URL).send().await?.error_for_status()?.bytes().await?;
    let map = tokio::task::spawn_blocking(move || -> Result<TitleMap> {
        #[derive(Deserialize)]
        struct Raw {
            id: Option<String>,
            name: Option<String>,
            #[serde(rename = "iconUrl")]
            icon_url: Option<String>,
        }
        let all: HashMap<String, Raw> = serde_json::from_slice(&raw)?;
        // Several store entries (bundles, editions) share one title id: keep the plainest name.
        let mut map: TitleMap = HashMap::new();
        for r in all.into_values() {
            let (Some(id), Some(name)) = (r.id, r.name) else { continue };
            let name = name.replace(['™', '®'], "").trim().to_string();
            let id = id.to_uppercase();
            match map.get(&id) {
                Some((existing, _)) if existing.len() <= name.len() => {}
                _ => {
                    map.insert(id, (name, r.icon_url));
                }
            }
        }
        Ok(map)
    })
    .await??;
    let encoded = zstd::encode_all(serde_json::to_vec(&map)?.as_slice(), 9)?;
    let _ = tokio::fs::create_dir_all(cache_dir(state)).await;
    let _ = tokio::fs::write(&path, encoded).await;
    Ok(map)
}
