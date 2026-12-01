//! Finding a portrait cover (2:3, like a game box on a shelf) for every game, without API keys.
//!
//! Sources, best first. A source's image counts only when it is portrait; the first square or
//! landscape one is kept in case nothing else turns up, and then cut to 2:3:
//!
//! 1. Steam library art (600×900) when the Steam app id is known
//! 2. SteamGridDB, when `SAVESYNC_STEAMGRIDDB_KEY` is set
//! 3. The RecompLauncher catalog (600×900 covers of ~2300 games: Switch, N64, SNES, PS1, …)
//! 4. Steam store search by title (PC games from Hydra, AnkerGames, custom folders, …)
//! 5. The box art from the game's Wikipedia article
//! 6. libretro-thumbnails box art (N64, SNES, GameCube, PlayStation, …)
//! 7. The Nintendo eShop icon (square) and the Steam header (wide)
//!
//! Title-based lookups only accept exact (normalised) title matches, so a game never gets
//! another game's cover. Every cover the server keeps is 2:3, so all apps show the same.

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

// ---- the shape of a cover ---------------------------------------------------------------------

/// Width and height, when the image can be read.
pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// Taller than wide, like a box: a cover as it is.
pub fn is_portrait(bytes: &[u8]) -> bool {
    size(bytes).is_some_and(|(w, h)| h as f32 >= w as f32 * 1.25)
}

/// Exactly 2:3 (within 3 %).
pub fn is_two_by_three(bytes: &[u8]) -> bool {
    size(bytes).is_some_and(|(w, h)| ((w as f32 / h.max(1) as f32) - 2.0 / 3.0).abs() <= 0.02)
}

/// Cuts an image to 2:3: the middle of a wide one, the upper part of a tall one (where the logo
/// and the faces are). At most 1200 × 1800, as JPEG. `None`: it is 2:3 already, or not readable.
pub fn to_two_by_three(bytes: &[u8]) -> Option<Vec<u8>> {
    if is_two_by_three(bytes) {
        return None;
    }
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    if w < 8 || h < 8 {
        return None;
    }
    let img = if w * 3 > h * 2 {
        let nw = (h * 2 / 3).max(1);
        img.crop_imm((w - nw) / 2, 0, nw, h)
    } else {
        let nh = (w * 3 / 2).max(1);
        img.crop_imm(0, ((h - nh) as f32 * 0.3) as u32, w, nh)
    };
    let img = if img.width() > 1200 { img.resize_exact(1200, 1800, image::imageops::FilterType::Lanczos3) } else { img };
    // Transparent parts (eShop icons can have some) on the dark of the apps, not on black.
    let rgba = img.to_rgba8();
    let bg = [17u32, 19, 26];
    let rgb = image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y).0;
        let a = p[3] as u32;
        let mix = |i: usize| ((p[i] as u32 * a + bg[i] * (255 - a)) / 255) as u8;
        image::Rgb([mix(0), mix(1), mix(2)])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&rgb).ok()?;
    Some(out)
}

pub async fn find(state: &Shared, q: &Lookup<'_>) -> Option<Found> {
    // The first square or wide image, in case no source has a portrait one.
    let mut fallback: Option<Vec<u8>> = None;
    macro_rules! consider {
        ($bytes:expr, $steam:expr) => {
            if let Some(b) = $bytes {
                if is_portrait(&b) {
                    return Some(Found { bytes: b, steam_id: $steam });
                }
                fallback.get_or_insert(b);
            }
        };
        ($bytes:expr) => {
            consider!($bytes, None)
        };
    }

    if let Some(id) = q.steam_id {
        consider!(first(state, steam_urls(id)).await);
    }
    if let Some(key) = &state.cfg.steamgriddb_key {
        let title = q.title_reliable.then_some(q.title);
        if let Ok(Some(url)) = crate::meta::steamgriddb_cover(state, key, q.steam_id, title).await {
            consider!(first(state, [url]).await);
        }
    }
    if q.title_reliable {
        if let Some(url) = crate::catalog::cover(state, q.system, q.title) {
            consider!(first(state, [url]).await);
        }
        if q.system == "pc" && q.steam_id.is_none() {
            if let Ok(Some(id)) = steam_search(state, q.title).await {
                consider!(first(state, steam_urls(id)).await, Some(id));
            }
        }
        match wikipedia_cover(state, q.title).await {
            Ok(Some(url)) => consider!(first(state, [url]).await),
            Ok(None) => {}
            Err(e) => tracing::debug!("wikipedia cover for {}: {e:#}", q.title),
        }
        match libretro_boxart(state, q.system, q.title).await {
            Ok(Some(url)) => consider!(first(state, [url]).await),
            Ok(None) => {}
            Err(e) => tracing::debug!("libretro thumbnails for {}: {e:#}", q.title),
        }
    }
    if let Some(icon) = q.switch_icon {
        consider!(first(state, [icon.to_string()]).await);
    }
    if let Some(id) = q.steam_id {
        consider!(first(state, [format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/header.jpg")]).await);
    }
    // Nothing portrait anywhere: the best other image. Saving it cuts it to 2:3.
    fallback.map(|b| Found { bytes: b, steam_id: None })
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
    use super::{best_boxart, is_portrait, is_two_by_three, size, to_two_by_three};

    fn png(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, _| image::Rgba([(x % 255) as u8, 80, 200, alpha]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn every_cover_ends_up_two_by_three() {
        // A Steam or catalog cover is kept as it is.
        let cover = png(600, 900, 255);
        assert!(is_portrait(&cover) && is_two_by_three(&cover));
        assert_eq!(to_two_by_three(&cover), None);
        // Landscape box art (SNES, N64): its middle.
        let wide = to_two_by_three(&png(640, 460, 255)).unwrap();
        assert_eq!(size(&wide), Some((306, 460)));
        // A square eShop icon with transparent parts: no black, the apps' dark instead.
        let icon = to_two_by_three(&png(512, 512, 0)).unwrap();
        assert_eq!(size(&icon), Some((341, 512)));
        let px = image::load_from_memory(&icon).unwrap().to_rgb8().get_pixel(5, 5).0;
        assert!(px[2] > 15 && px[2] < 40, "{px:?}");
        // A tall Wikipedia scan: the upper part, where the logo is.
        let tall = to_two_by_three(&png(270, 500, 255)).unwrap();
        assert!(is_two_by_three(&tall));
        // Huge ones are made smaller.
        assert_eq!(size(&to_two_by_three(&png(2400, 2400, 255)).unwrap()), Some((1200, 1800)));
        // Not an image: left alone.
        assert_eq!(to_two_by_three(b"nope"), None);
    }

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
