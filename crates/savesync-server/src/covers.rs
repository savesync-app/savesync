//! Finding cover art for every game, without API keys.
//!
//! Sources, best first; later ones are only asked when earlier ones have nothing:
//!
//! 1. Steam library art (600×900) when the Steam app id is known
//! 2. SteamGridDB, when `SAVESYNC_STEAMGRIDDB_KEY` is set
//! 3. The Nintendo eShop icon for Switch games (from the title database)
//! 4. Steam store search by title (PC games from Hydra, AnkerGames, custom folders, …)
//! 5. libretro-thumbnails box art (N64, SNES, GameCube, PlayStation, …: recomps and emulators)
//! 6. The box art from the game's Wikipedia article
//!
//! Title-based lookups only accept exact (normalised) title matches, so a game never gets
//! another game's cover. Games nothing is found for get a generated cover in the apps.

use crate::meta::{download_image, percent_encode};
use crate::state::Shared;
use anyhow::{anyhow, Result};
use savesync_core::names::normalize_title;
use savesync_core::now_ms;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

const MONTH_MS: i64 = 30 * 24 * 3600 * 1000;

pub struct Lookup<'a> {
    pub title: &'a str,
    pub system: &'a str,
    pub steam_id: Option<u32>,
    pub switch_icon: Option<&'a str>,
    /// False while the title is a placeholder such as "Switch title 0100…".
    pub title_reliable: bool,
}

/// What was found: the image bytes, and a Steam app id if a search found one.
pub struct Found {
    pub bytes: Vec<u8>,
    pub steam_id: Option<u32>,
}

fn steam_urls(id: u32) -> [String; 3] {
    [
        format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{id}/library_600x900_2x.jpg"),
        format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900_2x.jpg"),
        format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg"),
    ]
}

async fn first(state: &Shared, urls: impl IntoIterator<Item = String>) -> Option<Vec<u8>> {
    for url in urls {
        if let Ok(bytes) = download_image(state, &url).await {
            return Some(bytes);
        }
    }
    None
}

pub async fn find(state: &Shared, q: &Lookup<'_>) -> Option<Found> {
    let found = |bytes| Some(Found { bytes, steam_id: None });

    if let Some(id) = q.steam_id {
        if let Some(b) = first(state, steam_urls(id)).await {
            return found(b);
        }
    }
    if let Some(key) = &state.cfg.steamgriddb_key {
        let title = q.title_reliable.then_some(q.title);
        if let Ok(Some(url)) = crate::meta::steamgriddb_cover(state, key, q.steam_id, title).await {
            if let Some(b) = first(state, [url]).await {
                return found(b);
            }
        }
    }
    if let Some(icon) = q.switch_icon {
        if let Some(b) = first(state, [icon.to_string()]).await {
            return found(b);
        }
    }
    if q.title_reliable {
        if q.system == "pc" && q.steam_id.is_none() {
            if let Ok(Some(id)) = steam_search(state, q.title).await {
                if let Some(b) = first(state, steam_urls(id)).await {
                    return Some(Found { bytes: b, steam_id: Some(id) });
                }
            }
        }
        match libretro_boxart(state, q.system, q.title).await {
            Ok(Some(url)) => {
                if let Some(b) = first(state, [url]).await {
                    return found(b);
                }
            }
            Ok(None) => {}
            Err(e) => tracing::debug!("libretro thumbnails for {}: {e:#}", q.title),
        }
        match wikipedia_cover(state, q.title).await {
            Ok(Some(url)) => {
                if let Some(b) = first(state, [url]).await {
                    return found(b);
                }
            }
            Ok(None) => {}
            Err(e) => tracing::debug!("wikipedia cover for {}: {e:#}", q.title),
        }
    }
    if let Some(id) = q.steam_id {
        if let Some(b) = first(state, [format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/header.jpg")]).await {
            return found(b);
        }
    }
    None
}

// ---- Steam store search --------------------------------------------------------------

async fn steam_search(state: &Shared, title: &str) -> Result<Option<u32>> {
    #[derive(Deserialize)]
    struct Item {
        id: u32,
        name: String,
    }
    #[derive(Deserialize)]
    struct Resp {
        #[serde(default)]
        items: Vec<Item>,
    }
    let url = format!("https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US", percent_encode(title));
    let r: Resp = state.http.get(url).send().await?.error_for_status()?.json().await?;
    let want = normalize_title(title);
    Ok(r.items.into_iter().find(|i| normalize_title(&i.name) == want).map(|i| i.id))
}

// ---- libretro-thumbnails ----------------------------------------------------------------

/// GitHub repository of libretro-thumbnails per SaveSync system id.
fn libretro_repos(system: &str) -> &'static [&'static str] {
    match system {
        "n64" => &["Nintendo_-_Nintendo_64"],
        "snes" => &["Nintendo_-_Super_Nintendo_Entertainment_System"],
        "nes" => &["Nintendo_-_Nintendo_Entertainment_System"],
        "gba" => &["Nintendo_-_Game_Boy_Advance"],
        "gb" => &["Nintendo_-_Game_Boy", "Nintendo_-_Game_Boy_Color"],
        "nds" => &["Nintendo_-_Nintendo_DS"],
        "3ds" => &["Nintendo_-_Nintendo_3DS"],
        "gc" => &["Nintendo_-_GameCube"],
        "wii" => &["Nintendo_-_Wii"],
        "psx" => &["Sony_-_PlayStation"],
        "ps2" => &["Sony_-_PlayStation_2"],
        "ps3" => &["Sony_-_PlayStation_3"],
        "psp" => &["Sony_-_PlayStation_Portable"],
        "md" => &["Sega_-_Mega_Drive_-_Genesis"],
        "dc" => &["Sega_-_Dreamcast"],
        "saturn" => &["Sega_-_Saturn"],
        "x360" => &["Microsoft_-_Xbox_360"],
        _ => &[],
    }
}

type NameCache = HashMap<String, (Arc<Vec<String>>, i64)>;

fn name_cache() -> &'static Mutex<NameCache> {
    static C: OnceLock<Mutex<NameCache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// File names (without `.png`) in a repository's `Named_Boxarts`, cached for a month.
async fn boxart_names(state: &Shared, repo: &str) -> Result<Arc<Vec<String>>> {
    let mut cache = name_cache().lock().await;
    if let Some((names, at)) = cache.get(repo) {
        if now_ms() - at < MONTH_MS {
            return Ok(names.clone());
        }
    }
    let path = state.cfg.data.join("cache").join("libretro").join(format!("{repo}.json"));
    let fresh = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| (age.as_millis() as i64) < MONTH_MS);
    if fresh {
        if let Ok(names) = std::fs::read(&path).map_err(anyhow::Error::from).and_then(|b| Ok(serde_json::from_slice::<Vec<String>>(&b)?)) {
            let names = Arc::new(names);
            cache.insert(repo.to_string(), (names.clone(), now_ms()));
            return Ok(names);
        }
    }

    #[derive(Deserialize)]
    struct Tree {
        tree: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        path: String,
        sha: String,
    }
    let api = format!("https://api.github.com/repos/libretro-thumbnails/{repo}/git/trees");
    let root: Tree = state.http.get(format!("{api}/master")).send().await?.error_for_status()?.json().await?;
    let sha = root.tree.into_iter().find(|e| e.path == "Named_Boxarts").map(|e| e.sha).ok_or_else(|| anyhow!("no box art in {repo}"))?;
    let dir: Tree = state.http.get(format!("{api}/{sha}")).send().await?.error_for_status()?.json().await?;
    let names: Vec<String> = dir.tree.into_iter().filter_map(|e| e.path.strip_suffix(".png").map(String::from)).collect();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, serde_json::to_vec(&names)?);
    let names = Arc::new(names);
    cache.insert(repo.to_string(), (names.clone(), now_ms()));
    Ok(names)
}

/// Picks the plainest release of a title: USA/World/Europe first, without demo,
/// kiosk, beta or virtual-console tags.
pub fn best_boxart<'a>(names: &'a [String], title: &str) -> Option<&'a String> {
    const BAD: &[&str] = &["(demo", "(kiosk", "(beta", "(proto", "(debug", "(sample", "virtual console", "gamecube)", "(pirate", "(hack"];
    let want = normalize_title(title);
    if want.is_empty() {
        return None;
    }
    names
        .iter()
        .filter(|n| normalize_title(n) == want)
        .filter(|n| {
            let l = n.to_lowercase();
            !BAD.iter().any(|b| l.contains(b))
        })
        .min_by_key(|n| {
            let region = if n.contains("(USA") {
                0
            } else if n.contains("(World") {
                1
            } else if n.contains("(Europe") {
                2
            } else {
                3
            };
            (region, n.matches('(').count(), n.len())
        })
}

async fn libretro_boxart(state: &Shared, system: &str, title: &str) -> Result<Option<String>> {
    for repo in libretro_repos(system) {
        let names = boxart_names(state, repo).await?;
        if let Some(name) = best_boxart(&names, title) {
            return Ok(Some(format!(
                "https://raw.githubusercontent.com/libretro-thumbnails/{repo}/master/Named_Boxarts/{}.png",
                percent_encode(name)
            )));
        }
    }
    Ok(None)
}

// ---- Wikipedia ----------------------------------------------------------------------------

/// The lead image of the game's English Wikipedia article, which is its box art.
async fn wikipedia_cover(state: &Shared, title: &str) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Resp {
        query: Option<Query>,
    }
    #[derive(Deserialize)]
    struct Query {
        pages: HashMap<String, Page>,
    }
    #[derive(Deserialize)]
    struct Page {
        title: String,
        #[serde(default)]
        index: u32,
        original: Option<Img>,
    }
    #[derive(Deserialize)]
    struct Img {
        source: String,
    }
    let search = format!("{title} video game");
    let url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&format=json&generator=search&gsrlimit=6&prop=pageimages&piprop=original&pilicense=any&redirects=1&gsrsearch={}",
        percent_encode(&search)
    );
    let r: Resp = state.http.get(url).send().await?.error_for_status()?.json().await?;
    let want = normalize_title(title);
    let mut pages: Vec<Page> = r.query.map(|q| q.pages.into_values().collect()).unwrap_or_default();
    pages.sort_by_key(|p| p.index);
    // "Celeste (video game)" matches "Celeste": the disambiguation in brackets is ignored.
    Ok(pages
        .into_iter()
        .filter(|p| normalize_title(&p.title) == want)
        .find_map(|p| p.original.map(|i| i.source)))
}

#[cfg(test)]
mod tests {
    use super::best_boxart;

    #[test]
    fn picks_the_plain_usa_release() {
        let names: Vec<String> = [
            "Legend of Zelda, The - Majora's Mask (Europe) (En,Fr,De,Es) (Rev 1)",
            "Legend of Zelda, The - Majora's Mask (USA) (Demo) (Kiosk)",
            "Legend of Zelda, The - Majora's Mask (USA) (GameCube)",
            "Legend of Zelda, The - Majora's Mask (USA)",
            "Legend of Zelda, The - Majora's Mask - Redux (USA)",
            "Legend of Zelda, The - Ocarina of Time (USA)",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            best_boxart(&names, "The Legend of Zelda: Majora's Mask").map(String::as_str),
            Some("Legend of Zelda, The - Majora's Mask (USA)")
        );
        assert_eq!(best_boxart(&names, "Majora's Mask"), None);
    }
}
