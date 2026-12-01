//! A compact index of the community-maintained Ludusavi manifest
//! (<https://github.com/mtkennerly/ludusavi-manifest>), which knows where
//! thousands of PC games keep their saves.
//!
//! The server downloads the large YAML file once a week, keeps only what we
//! need (save paths, Steam ids, install folders) and serves it zstd-compressed
//! to devices, so a Steam Deck never has to parse 30 MB of YAML.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MANIFEST_URL: &str = "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/master/data/manifest.yaml";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LudusaviIndex {
    pub fetched_at: i64,
    pub games: Vec<LudusaviGame>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LudusaviGame {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam: Option<u32>,
    /// Folder names the game is usually installed into (`<game>` / `<base>`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub install: Vec<String>,
    /// The game already syncs through Steam Cloud.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cloud_steam: bool,
    pub files: Vec<LudusaviPath>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LudusaviPath {
    /// Path with Ludusavi placeholders, e.g. `<winAppData>/Hades`.
    pub p: String,
    /// Operating systems this path applies to; empty means any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os: Vec<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl LudusaviIndex {
    pub fn to_compressed(&self) -> anyhow::Result<Vec<u8>> {
        let json = serde_json::to_vec(self)?;
        Ok(zstd::encode_all(json.as_slice(), 9)?)
    }

    pub fn from_compressed(bytes: &[u8]) -> anyhow::Result<Self> {
        let json = zstd::decode_all(bytes)?;
        Ok(serde_json::from_slice(&json)?)
    }

    pub fn lookup(&self) -> IndexLookup<'_> {
        let mut by_steam = HashMap::new();
        let mut by_install: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_name = HashMap::new();
        for (i, g) in self.games.iter().enumerate() {
            if let Some(id) = g.steam {
                by_steam.entry(id).or_insert(i);
            }
            for dir in &g.install {
                by_install.entry(dir.to_lowercase()).or_default().push(i);
            }
            by_name.entry(crate::names::normalize_title(&g.name)).or_insert(i);
        }
        IndexLookup { index: self, by_steam, by_install, by_name }
    }
}

pub struct IndexLookup<'a> {
    pub index: &'a LudusaviIndex,
    by_steam: HashMap<u32, usize>,
    by_install: HashMap<String, Vec<usize>>,
    by_name: HashMap<String, usize>,
}

impl<'a> IndexLookup<'a> {
    pub fn by_steam(&self, id: u32) -> Option<&'a LudusaviGame> {
        self.by_steam.get(&id).map(|&i| &self.index.games[i])
    }
    pub fn by_install_dir(&self, dir: &str) -> Vec<&'a LudusaviGame> {
        self.by_install
            .get(&dir.to_lowercase())
            .map(|v| v.iter().map(|&i| &self.index.games[i]).collect())
            .unwrap_or_default()
    }
    pub fn by_title(&self, title: &str) -> Option<&'a LudusaviGame> {
        self.by_name.get(&crate::names::normalize_title(title)).map(|&i| &self.index.games[i])
    }
}

#[cfg(feature = "manifest-build")]
pub fn build_index(yaml: &[u8]) -> anyhow::Result<LudusaviIndex> {
    use std::collections::BTreeMap;

    #[derive(Deserialize)]
    struct RawGame {
        #[serde(default)]
        files: BTreeMap<String, RawFile>,
        #[serde(default, rename = "installDir")]
        install_dir: BTreeMap<String, serde_yaml::Value>,
        #[serde(default)]
        steam: Option<RawSteam>,
        #[serde(default)]
        cloud: Option<RawCloud>,
    }
    #[derive(Deserialize, Default)]
    struct RawFile {
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        when: Vec<RawWhen>,
    }
    #[derive(Deserialize)]
    struct RawWhen {
        #[serde(default)]
        os: Option<String>,
    }
    #[derive(Deserialize)]
    struct RawSteam {
        #[serde(default)]
        id: Option<u32>,
    }
    #[derive(Deserialize)]
    struct RawCloud {
        #[serde(default)]
        steam: bool,
    }

    let raw: BTreeMap<String, Option<RawGame>> = serde_yaml::from_slice(yaml)?;
    let mut games = Vec::with_capacity(raw.len());
    for (name, game) in raw {
        let Some(game) = game else { continue };
        let files: Vec<LudusaviPath> = game
            .files
            .into_iter()
            .filter(|(_, f)| f.tags.is_empty() || f.tags.iter().any(|t| t == "save"))
            .map(|(p, f)| {
                let mut os: Vec<String> = f.when.into_iter().filter_map(|w| w.os).collect();
                os.sort();
                os.dedup();
                LudusaviPath { p, os }
            })
            .collect();
        if files.is_empty() {
            continue;
        }
        games.push(LudusaviGame {
            name,
            steam: game.steam.and_then(|s| s.id),
            install: game.install_dir.into_keys().collect(),
            cloud_steam: game.cloud.map(|c| c.steam).unwrap_or(false),
            files,
        });
    }
    Ok(LudusaviIndex { fetched_at: crate::now_ms(), games })
}

#[cfg(all(test, feature = "manifest-build"))]
mod tests {
    use super::*;

    #[test]
    fn builds_index_from_yaml() {
        let yaml = br#"
Hades:
  files:
    <winDocuments>/Saved Games/Hades:
      tags: [save]
      when:
        - os: windows
    <winDocuments>/Saved Games/Hades/config.sjson:
      tags: [config]
  installDir:
    Hades: {}
  steam:
    id: 1145360
  cloud:
    steam: true
Empty Game:
  steam:
    id: 1
"#;
        let idx = build_index(yaml).unwrap();
        assert_eq!(idx.games.len(), 1);
        let g = &idx.games[0];
        assert_eq!(g.steam, Some(1145360));
        assert!(g.cloud_steam);
        assert_eq!(g.files.len(), 1);
        assert_eq!(g.files[0].os, vec!["windows".to_string()]);
        let lookup = idx.lookup();
        assert!(lookup.by_steam(1145360).is_some());
        assert_eq!(lookup.by_install_dir("hades").len(), 1);
    }
}
