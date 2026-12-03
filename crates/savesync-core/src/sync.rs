//! The sync engine.
//!
//! For every source we compare three versions of its files:
//!
//! * **local**: what is on disk right now,
//! * **base**: what local and server agreed on at the last sync,
//! * **remote**: the part of the server's current checkpoint this source owns.
//!
//! | local changed | remote changed | action                                             |
//! |---------------|----------------|----------------------------------------------------|
//! | yes           | no             | upload a new checkpoint                            |
//! | no            | yes            | download (only in `sync` mode)                     |
//! | yes           | yes            | conflict: newest save wins, the other one is kept as a conflict checkpoint |
//!
//! Nothing is ever deleted from the server by a sync: every overwritten state stays
//! in the checkpoint history until the retention policy prunes it.

use crate::adapters::{self, DetectedSource};
use crate::client::{ApiError, Client};
use crate::config::{platform, AgentConfig, AppPaths};
use crate::convert::{self, SaveFormat};
use crate::fsglob::{self, CiResolver, LocalFile, Matcher};
use crate::ludusavi::LudusaviIndex;
use crate::model::*;
use crate::now_ms;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    #[default]
    Idle,
    Syncing,
    Offline,
    Unpaired,
    Paused,
    Error,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    /// Local save equals the server.
    Synced,
    Uploaded,
    Downloaded,
    /// Both sides changed; the newer one won, the other was kept as a checkpoint.
    Conflict,
    /// Another device has a newer save, but this source is in backup mode.
    Behind,
    /// Nothing saved here yet.
    Empty,
    Off,
    Paused,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceStatus {
    pub id: String,
    pub game_id: Option<String>,
    pub title: String,
    pub system: String,
    pub kind: String,
    pub label: String,
    pub root: String,
    pub mode: SyncMode,
    pub default_mode: SyncMode,
    pub state: SourceState,
    pub message: Option<String>,
    pub last_sync: Option<i64>,
    pub files: u32,
    pub size: u64,
    pub potential: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EngineStatus {
    pub phase: Phase,
    pub paired: bool,
    pub paused: bool,
    pub server_url: Option<String>,
    pub server_name: Option<String>,
    pub device_name: String,
    pub last_run: Option<i64>,
    pub last_error: Option<String>,
    pub progress: Option<String>,
    pub watching: u32,
    pub sources: Vec<SourceStatus>,
    pub report: Option<SyncReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SyncReport {
    pub uploaded: u32,
    pub downloaded: u32,
    pub conflicts: u32,
    pub errors: u32,
    pub unchanged: u32,
    pub titles_changed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SyncFilter {
    All,
    Game(String),
    Source(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SourceMemory {
    game_id: Option<String>,
    base_snapshot: Option<String>,
    base_digest: Option<String>,
    last_sync: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HashEntry {
    size: u64,
    mtime: i64,
    hash: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StateFile {
    #[serde(default)]
    sources: HashMap<String, SourceMemory>,
    #[serde(default)]
    hashes: HashMap<String, HashEntry>,
    #[serde(default)]
    ludusavi_etag: Option<String>,
    #[serde(default)]
    ludusavi_checked: i64,
    #[serde(default)]
    server_name: Option<String>,
}

/// Another device changed this save while this one uploaded it: decide again with its checkpoint.
#[derive(Debug, Clone)]
struct HeadMoved(String);

impl std::fmt::Display for HeadMoved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("another device saved this game at the same moment")
    }
}

impl std::error::Error for HeadMoved {}

pub struct Engine {
    paths: AppPaths,
    config: RwLock<AgentConfig>,
    state: Mutex<StateFile>,
    index: RwLock<Option<Arc<LudusaviIndex>>>,
    /// ETag and check time of the index in memory. Not the ones in the state file: another app
    /// on this device may have downloaded a newer index since this one loaded its copy.
    index_meta: Mutex<(Option<String>, i64)>,
    status: RwLock<EngineStatus>,
    sync_lock: tokio::sync::Mutex<()>,
    events: broadcast::Sender<EngineStatus>,
    watch_dirs: Mutex<Vec<std::path::PathBuf>>,
}

/// Saves converted from another format, by content hash: they are not on the server.
#[derive(Default)]
struct Converted {
    blobs: HashMap<String, Vec<u8>>,
}

/// One local file with its content hash.
#[derive(Clone)]
struct Hashed {
    file: LocalFile,
    entry: FileEntry,
}

impl Engine {
    pub fn load(paths: AppPaths) -> Result<Arc<Engine>> {
        let config = paths.load_config()?;
        let state: StateFile = std::fs::read(&paths.state_file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let index = std::fs::read(paths.cache_dir.join("ludusavi.json.zst"))
            .ok()
            .and_then(|b| LudusaviIndex::from_compressed(&b).ok())
            .map(Arc::new);
        let status = EngineStatus {
            phase: if config.is_paired() { Phase::Idle } else { Phase::Unpaired },
            paired: config.is_paired(),
            paused: config.paused,
            server_url: config.server_url.clone(),
            server_name: state.server_name.clone(),
            device_name: config.device_name.clone(),
            ..Default::default()
        };
        let (events, _) = broadcast::channel(32);
        let index_meta = if index.is_some() { (state.ludusavi_etag.clone(), state.ludusavi_checked) } else { (None, 0) };
        Ok(Arc::new(Engine {
            paths,
            config: RwLock::new(config),
            state: Mutex::new(state),
            index: RwLock::new(index),
            index_meta: Mutex::new(index_meta),
            status: RwLock::new(status),
            sync_lock: tokio::sync::Mutex::new(()),
            events,
            watch_dirs: Mutex::new(Vec::new()),
        }))
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn config(&self) -> AgentConfig {
        self.config.read().unwrap().clone()
    }

    /// Changes the config on disk. Another app on this device may have changed it since this one
    /// read it, so the change is made to what is on disk now.
    pub fn update_config(&self, f: impl FnOnce(&mut AgentConfig)) -> Result<AgentConfig> {
        let _lock = self.file_lock("config.lock").map_err(|e| tracing::warn!("config lock: {e}")).ok();
        let mut cfg = self.paths.load_config().unwrap_or_else(|_| self.config());
        f(&mut cfg);
        self.paths.save_config(&cfg)?;
        *self.config.write().unwrap() = cfg.clone();
        self.apply_config(&cfg);
        Ok(cfg)
    }

    fn apply_config(&self, cfg: &AgentConfig) {
        self.patch_status(|s| {
            s.paired = cfg.is_paired();
            s.paused = cfg.paused;
            s.server_url = cfg.server_url.clone();
            s.device_name = cfg.device_name.clone();
            if !cfg.is_paired() {
                s.phase = Phase::Unpaired;
            } else if cfg.paused {
                s.phase = Phase::Paused;
            } else if matches!(s.phase, Phase::Unpaired | Phase::Paused) {
                s.phase = Phase::Idle;
            }
            for src in &mut s.sources {
                src.mode = cfg.source_modes.get(&src.id).copied().unwrap_or(src.default_mode);
            }
        });
    }

    // ---- other apps on this device ----------------------------------------------------
    //
    // The desktop app, the agent of the Steam Deck plugin and the `savesync` command share one
    // config and one state file. On a Steam Deck the plugin's agent keeps running in desktop
    // mode, next to the desktop app. So only one of them syncs at a time, and each sync starts
    // from what the others wrote.

    fn file_lock(&self, name: &str) -> std::io::Result<std::fs::File> {
        let file = self.open_lock(name)?;
        file.lock()?;
        Ok(file)
    }

    fn open_lock(&self, name: &str) -> std::io::Result<std::fs::File> {
        let path = self.paths.state_file.with_file_name(name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)
    }

    /// Waits until no other app on this device syncs. Held until the file is dropped.
    async fn device_lock(&self) -> std::io::Result<std::fs::File> {
        let file = self.open_lock("sync.lock")?;
        let mut waiting = false;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) => {
                    if !waiting {
                        waiting = true;
                        self.progress(Some("Waiting for SaveSync in another app on this device…".into()));
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
    }

    /// Reads the config and the sync state again, as another app may have changed them.
    fn reload(&self) {
        match self.paths.load_config() {
            Ok(cfg) => {
                *self.config.write().unwrap() = cfg.clone();
                self.apply_config(&cfg);
            }
            Err(e) => tracing::warn!("keeping the config in memory: {e:#}"),
        }
        if let Some(st) = std::fs::read(&self.paths.state_file).ok().and_then(|b| serde_json::from_slice::<StateFile>(&b).ok()) {
            *self.state.lock().unwrap() = st;
        }
    }

    pub fn status(&self) -> EngineStatus {
        self.status.read().unwrap().clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EngineStatus> {
        self.events.subscribe()
    }

    fn patch_status(&self, f: impl FnOnce(&mut EngineStatus)) {
        let snapshot = {
            let mut s = self.status.write().unwrap();
            f(&mut s);
            s.clone()
        };
        let _ = self.events.send(snapshot);
    }

    fn progress(&self, text: Option<String>) {
        self.patch_status(|s| s.progress = text);
    }

    pub fn client(&self) -> Option<Client> {
        let cfg = self.config.read().unwrap();
        Some(Client::new(cfg.server_url.as_deref()?, Some(cfg.token.clone()?)))
    }

    /// Directories worth watching for changes (static parts of the save patterns).
    pub fn watch_dirs(&self) -> Vec<std::path::PathBuf> {
        self.watch_dirs.lock().unwrap().clone()
    }

    pub fn set_watching(&self, n: u32) {
        self.patch_status(|s| s.watching = n);
    }

    // ---- pairing ------------------------------------------------------------

    /// Pairs with a server using a pairing code or the admin password.
    pub async fn pair(&self, server: &str, secret: &str, device_name: Option<String>) -> Result<PairResponse> {
        // Tries https, SaveSync's port and redirects, so an address behind a reverse proxy works too.
        let (url, info) = crate::client::discover(server).await.map_err(|e| match e {
            ApiError::Network(m) => anyhow!("No SaveSync server found at {server} ({m}). Check the address."),
            e => anyhow!("{e}"),
        })?;
        let client = Client::new(&url, None);
        if info.needs_setup {
            return Err(anyhow!("open {url} in a browser first and set the admin password"));
        }
        let secret = secret.trim();
        let cleaned: String = secret.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let looks_like_code = cleaned.len() == 6 && secret.len() <= 8;
        let name = device_name.unwrap_or_else(|| self.config().device_name);
        let req = PairRequest {
            code: looks_like_code.then(|| cleaned.to_uppercase()),
            password: (!looks_like_code).then(|| secret.to_string()),
            name: name.clone(),
            platform: platform(),
            version: Some(crate::VERSION.to_string()),
        };
        let resp = client.pair(&req).await.map_err(|e| match e {
            ApiError::Unauthorized => anyhow!("wrong or expired pairing code / password"),
            e => anyhow!("{e}"),
        })?;
        self.update_config(|c| {
            c.server_url = Some(url.clone());
            c.token = Some(resp.token.clone());
            c.device_id = Some(resp.device_id.clone());
            c.device_name = name;
        })?;
        {
            let mut st = self.state.lock().unwrap();
            st.sources.clear();
            st.server_name = Some(resp.server_name.clone());
        }
        self.save_state();
        self.patch_status(|s| {
            s.server_name = Some(resp.server_name.clone());
            s.phase = Phase::Idle;
            s.last_error = None;
        });
        Ok(resp)
    }

    pub fn unpair(&self) -> Result<()> {
        self.update_config(|c| {
            c.token = None;
            c.device_id = None;
        })?;
        self.state.lock().unwrap().sources.clear();
        self.save_state();
        Ok(())
    }

    pub fn set_source_mode(&self, source_id: &str, mode: Option<SyncMode>) -> Result<()> {
        self.update_config(|c| match mode {
            Some(m) => {
                c.source_modes.insert(source_id.to_string(), m);
            }
            None => {
                c.source_modes.remove(source_id);
            }
        })?;
        Ok(())
    }

    // ---- state ----------------------------------------------------------------

    fn save_state(&self) {
        let bytes = {
            let st = self.state.lock().unwrap();
            serde_json::to_vec(&*st)
        };
        if let Ok(bytes) = bytes {
            if let Err(e) = crate::config::write_private(&self.paths.state_file, &bytes) {
                tracing::warn!("could not save state: {e}");
            }
        }
    }

    fn memory(&self, id: &str) -> SourceMemory {
        self.state.lock().unwrap().sources.get(id).cloned().unwrap_or_default()
    }

    fn remember(&self, id: &str, game_id: &str, snapshot: Option<String>, digest: String) {
        let mut st = self.state.lock().unwrap();
        st.sources.insert(
            id.to_string(),
            SourceMemory { game_id: Some(game_id.into()), base_snapshot: snapshot, base_digest: Some(digest), last_sync: Some(now_ms()) },
        );
    }

    // ---- game database ----------------------------------------------------------

    async fn refresh_index(&self, client: &Client) {
        let (etag, checked) = self.index_meta.lock().unwrap().clone();
        let have = self.index.read().unwrap().is_some();
        if have && now_ms() - checked < 12 * 3600 * 1000 {
            return;
        }
        let etag = if have { etag } else { None };
        match client.ludusavi(etag.as_deref()).await {
            Ok(Some((bytes, new_etag))) => match LudusaviIndex::from_compressed(&bytes) {
                Ok(index) => {
                    let _ = std::fs::create_dir_all(&self.paths.cache_dir);
                    let _ = std::fs::write(self.paths.cache_dir.join("ludusavi.json.zst"), &bytes);
                    *self.index.write().unwrap() = Some(Arc::new(index));
                    *self.index_meta.lock().unwrap() = (new_etag.clone(), now_ms());
                    let mut st = self.state.lock().unwrap();
                    st.ludusavi_etag = new_etag;
                    st.ludusavi_checked = now_ms();
                }
                Err(e) => tracing::warn!("invalid game database from server: {e}"),
            },
            Ok(None) => self.index_meta.lock().unwrap().1 = now_ms(),
            Err(e) => tracing::debug!("game database not available yet: {e}"),
        }
    }

    /// Scans this machine without talking to the server.
    pub async fn scan(&self) -> Vec<DetectedSource> {
        let cfg = self.config();
        let index = self.index.read().unwrap().clone();
        tokio::task::spawn_blocking(move || adapters::scan_all(&cfg, index.as_deref())).await.unwrap_or_default()
    }

    // ---- sync -------------------------------------------------------------------

    pub async fn sync(&self, filter: SyncFilter) -> Result<SyncReport> {
        let _guard = self.sync_lock.lock().await;
        let _device = match self.device_lock().await {
            Ok(f) => Some(f),
            Err(e) => {
                tracing::warn!("could not lock {}: {e}", self.paths.state_file.display());
                None
            }
        };
        self.reload();
        let cfg = self.config();
        if !cfg.is_paired() {
            self.patch_status(|s| s.phase = Phase::Unpaired);
            return Err(anyhow!("this device is not paired with a SaveSync server yet"));
        }
        if cfg.paused && filter == SyncFilter::All {
            self.patch_status(|s| s.phase = Phase::Paused);
            return Ok(SyncReport::default());
        }
        let client = self.client().context("not paired")?;
        self.patch_status(|s| {
            s.phase = Phase::Syncing;
            s.progress = Some("Looking for saves…".into());
        });

        let mut result = self.sync_inner(&cfg, &client, &filter).await;
        // The server moved, for example behind a reverse proxy that now redirects to https:
        // check the new address, keep it and sync again.
        if let Some(ApiError::Moved(to)) = result.as_ref().err().and_then(|e| e.downcast_ref::<ApiError>()) {
            let to = to.clone();
            if let Ok(info) = Client::new(&to, None).info().await {
                if info.app.as_deref().unwrap_or("savesync") == "savesync" {
                    tracing::info!("the server moved to {to}");
                    if self.update_config(|c| c.server_url = Some(to.clone())).is_ok() {
                        let client = self.client().context("not paired")?;
                        result = self.sync_inner(&cfg, &client, &filter).await;
                    }
                }
            }
        }
        let now = now_ms();
        match &result {
            Ok((report, statuses)) => {
                let statuses = statuses.clone();
                let report = report.clone();
                self.patch_status(move |s| {
                    s.phase = if cfg.paused { Phase::Paused } else { Phase::Idle };
                    s.last_run = Some(now);
                    s.last_error = None;
                    s.progress = None;
                    if filter == SyncFilter::All {
                        s.sources = statuses;
                    } else {
                        for st in statuses {
                            match s.sources.iter_mut().find(|x| x.id == st.id) {
                                Some(x) => *x = st,
                                None => s.sources.push(st),
                            }
                        }
                    }
                    s.report = Some(report);
                });
            }
            Err(e) => {
                let offline = e.downcast_ref::<ApiError>().is_some_and(|e| e.is_offline());
                let msg = e.to_string();
                self.patch_status(move |s| {
                    s.phase = if offline { Phase::Offline } else { Phase::Error };
                    s.last_error = Some(msg);
                    s.progress = None;
                });
            }
        }
        self.save_state();
        result.map(|(r, _)| r)
    }

    async fn sync_inner(&self, cfg: &AgentConfig, client: &Client, filter: &SyncFilter) -> Result<(SyncReport, Vec<SourceStatus>)> {
        let games = client.games().await?;
        self.refresh_index(client).await;
        let index = self.index.read().unwrap().clone();

        let cfg2 = cfg.clone();
        let games2 = games.clone();
        let (local, candidates) = tokio::task::spawn_blocking(move || {
            let local = adapters::scan_all(&cfg2, index.as_deref());
            let local_keys: HashSet<&String> = local.iter().flat_map(|s| s.identity.keys.iter()).collect();
            let unmatched: Vec<Game> =
                games2.iter().filter(|g| !g.keys.iter().any(|k| local_keys.contains(k))).cloned().collect();
            let candidates = adapters::candidates(&cfg2, index.as_deref(), &unmatched);
            (local, candidates)
        })
        .await?;

        // Remember which directories to watch.
        {
            let mut dirs: Vec<std::path::PathBuf> = local.iter().flat_map(watch_dirs_of).collect();
            dirs.sort();
            dirs.dedup();
            *self.watch_dirs.lock().unwrap() = dirs;
        }

        let mut by_key: HashMap<&str, usize> = HashMap::new();
        for (i, g) in games.iter().enumerate() {
            for k in &g.keys {
                by_key.insert(k.as_str(), i);
            }
        }
        let mut work: Vec<(DetectedSource, Option<String>)> = local
            .into_iter()
            .map(|s| {
                let gid = s.identity.keys.iter().find_map(|k| by_key.get(k.as_str())).map(|&i| games[i].id.clone());
                (s, gid)
            })
            .collect();
        work.extend(candidates.into_iter().map(|(gid, s)| (s, Some(gid))));

        work.retain(|(s, gid)| match filter {
            SyncFilter::All => true,
            SyncFilter::Game(g) => gid.as_deref() == Some(g.as_str()),
            SyncFilter::Source(id) => &s.id == id,
        });

        let mut games: HashMap<String, Game> = games.into_iter().map(|g| (g.id.clone(), g)).collect();
        let mut report = SyncReport::default();
        let mut statuses = Vec::new();
        let total = work.len();
        for (i, (src, gid)) in work.into_iter().enumerate() {
            let mode = cfg.source_modes.get(&src.id).copied().unwrap_or(src.default_mode);
            self.progress(Some(format!("{} ({}/{})", src.identity.title, i + 1, total)));
            let mut status = SourceStatus {
                id: src.id.clone(),
                game_id: gid.clone(),
                title: gid.as_ref().and_then(|g| games.get(g)).map(|g| g.title.clone()).unwrap_or(src.identity.title.clone()),
                system: src.identity.system.clone(),
                kind: src.kind.clone(),
                label: src.label.clone(),
                root: src.display_root.clone(),
                mode,
                default_mode: src.default_mode,
                state: SourceState::Synced,
                message: None,
                last_sync: self.memory(&src.id).last_sync,
                files: 0,
                size: 0,
                potential: src.potential,
            };
            if mode == SyncMode::Off {
                status.state = SourceState::Off;
                statuses.push(status);
                continue;
            }
            let game = gid.as_ref().and_then(|g| games.get(g)).cloned();
            let mut result = self.sync_source(cfg, client, &src, game.clone(), mode, &mut status).await;
            if let Some(HeadMoved(id)) = result.as_ref().err().and_then(|e| e.downcast_ref::<HeadMoved>()).cloned() {
                tracing::info!("{}: another device saved it at the same moment, looking again", src.identity.title);
                let fresh: Option<Game> = client.get(&format!("/games/{id}")).await.ok();
                result = self.sync_source(cfg, client, &src, fresh.or(game), mode, &mut status).await;
            }
            match result {
                Ok(Some(updated)) => {
                    status.game_id = Some(updated.id.clone());
                    status.title = updated.title.clone();
                    games.insert(updated.id.clone(), updated);
                }
                Ok(None) => {}
                Err(e) => {
                    if let Some(api) = e.downcast_ref::<ApiError>() {
                        if api.is_offline() || matches!(api, ApiError::Unauthorized) {
                            return Err(e);
                        }
                    }
                    tracing::warn!("{}: {e:#}", src.identity.title);
                    status.state = SourceState::Error;
                    status.message = Some(format!("{e:#}"));
                }
            }
            match status.state {
                SourceState::Uploaded => report.uploaded += 1,
                SourceState::Downloaded => report.downloaded += 1,
                SourceState::Conflict => report.conflicts += 1,
                SourceState::Error => report.errors += 1,
                _ => report.unchanged += 1,
            }
            if matches!(status.state, SourceState::Uploaded | SourceState::Downloaded | SourceState::Conflict) {
                report.titles_changed.push(status.title.clone());
                status.last_sync = Some(now_ms());
            }
            statuses.push(status);
        }
        self.prune_hash_cache(&statuses);
        statuses.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        Ok((report, statuses))
    }

    /// Syncs one source; returns the game if it changed on the server.
    async fn sync_source(
        &self,
        cfg: &AgentConfig,
        client: &Client,
        src: &DetectedSource,
        game: Option<Game>,
        mode: SyncMode,
        status: &mut SourceStatus,
    ) -> Result<Option<Game>> {
        let matcher = src.matcher()?;
        let local = self.collect_hashed(src).await?;
        status.files = local.len() as u32;
        status.size = local.iter().map(|h| h.entry.size).sum();
        let local_entries: Vec<FileEntry> = local.iter().map(|h| h.entry.clone()).collect();
        let local_digest = manifest_digest(&local_entries);
        let report = src.report(mode);

        // Find or create the game on the server and make sure it knows this source.
        let my_device = cfg.device_id.clone().unwrap_or_default();
        let mut changed_game = None;
        let mut game = match game {
            Some(g) => g,
            None if local_entries.is_empty() => {
                status.state = SourceState::Empty;
                return Ok(None);
            }
            None => {
                let g = client.resolve(&ResolveRequest { identity: src.identity.clone(), source: report.clone() }).await?;
                changed_game = Some(g.clone());
                g
            }
        };
        let registered = game.sources.iter().any(|s| s.local_id == src.id && s.device_id == my_device && s.mode == mode);
        if !registered && !(src.potential && local_entries.is_empty()) {
            game = client.resolve(&ResolveRequest { identity: src.identity.clone(), source: report.clone() }).await?;
            changed_game = Some(game.clone());
        }

        let mut memory = self.memory(&src.id);
        if memory.game_id.as_deref() != Some(game.id.as_str()) {
            // First sync of this source, or games were merged on the server.
            memory = SourceMemory::default();
        }

        // The remote side: the files of the current checkpoint this source owns. A source whose
        // format SaveSync converts always looks at the checkpoint: another format may be newer.
        let convertible = src.format.is_some();
        let mut head_detail = match &game.head {
            Some(h) if convertible || memory.base_snapshot.as_deref() != Some(h.as_str()) => Some(client.snapshot(&game.id, h).await?),
            _ => None,
        };
        // The save in another format (a recomp's for an emulator, or the other way round), turned
        // into this source's format when the checkpoint has none of its own yet.
        let mut converted = Converted::default();
        let mut other_formats = false;
        if let (Some(fmt), Some(detail)) = (&src.format, head_detail.as_mut()) {
            // Also the same format under another name (another device's ROM was named differently).
            other_formats = detail.files.iter().any(|f| !matcher.is_match(&f.path) && convert::group_of(&f.path, f.size).is_some());
            if other_formats && !detail.files.iter().any(|f| matcher.is_match(&f.path)) {
                if let Some((entry, data)) = self.convert_for(client, src, fmt, detail, &matcher, &local).await? {
                    converted.blobs.insert(entry.hash.clone(), data);
                    detail.files.push(entry);
                }
            }
        }
        let remote_digest = match (&game.head, &head_detail) {
            (None, _) => None,
            (Some(_), Some(d)) => Some(manifest_digest(d.files.iter().filter(|f| matcher.is_match(&f.path)))),
            (Some(_), None) => memory.base_digest.clone(),
        };
        let empty = manifest_digest([]);
        let remote_present = remote_digest.as_ref().is_some_and(|d| d != &empty);
        // An emulator's fresh, never-written save is no save: it must not replace the recomp's.
        let local_empty = local_entries.is_empty() || (other_formats && self.local_is_blank(src, &local).await);

        if remote_present && remote_digest.as_deref() == Some(local_digest.as_str()) {
            self.remember(&src.id, &game.id, game.head.clone(), local_digest);
            status.state = SourceState::Synced;
            return Ok(changed_game);
        }
        if local_empty && !remote_present {
            status.state = SourceState::Empty;
            return Ok(changed_game);
        }

        let base = memory.base_digest.as_deref();
        let local_changed = base != Some(local_digest.as_str());
        let remote_changed = base != remote_digest.as_deref();

        enum Action {
            Upload,
            Download,
            Conflict,
        }
        let action = if local_empty {
            // Never upload "no save" over an existing one (fresh install, wiped prefix, …).
            Action::Download
        } else if !remote_present {
            Action::Upload
        } else {
            match (local_changed, remote_changed) {
                (true, false) => Action::Upload,
                (false, true) => Action::Download,
                _ => Action::Conflict,
            }
        };

        match action {
            Action::Upload => {
                let snap = self
                    .upload(client, src, &mut game, &local, &matcher, &report, SnapshotKind::Auto, None, true, remote_digest.as_deref())
                    .await?;
                self.remember(&src.id, &game.id, Some(snap.id.clone()), local_digest);
                status.state = SourceState::Uploaded;
                Ok(Some(game))
            }
            Action::Download => {
                if mode != SyncMode::Sync {
                    status.state = SourceState::Behind;
                    status.message = Some("A newer save from another device is available (backup mode).".into());
                    return Ok(changed_game);
                }
                let detail = match head_detail {
                    Some(d) => d,
                    None => client.snapshot(&game.id, game.head.as_deref().unwrap_or_default()).await?,
                };
                let digest = self.download(client, src, &detail, &local, &matcher, &converted).await?;
                self.remember(&src.id, &game.id, Some(detail.snapshot.id.clone()), digest);
                let what = if converted.blobs.is_empty() { "the latest save" } else { "the latest save, converted" };
                let _ = client
                    .report("download", Some(&game.id), &format!("{} downloaded {what} ({})", cfg.device_name, src.label))
                    .await;
                status.state = SourceState::Downloaded;
                // A save that was just created here (e.g. an Eden save placed into Citron on this
                // device) now exists, so the server should list this device for the game right away.
                if !registered {
                    if let Ok(g) = client.resolve(&ResolveRequest { identity: src.identity.clone(), source: report.clone() }).await {
                        return Ok(Some(g));
                    }
                }
                Ok(changed_game)
            }
            Action::Conflict => {
                let detail = match head_detail {
                    Some(d) => d,
                    None => client.snapshot(&game.id, game.head.as_deref().unwrap_or_default()).await?,
                };
                let local_newest = local.iter().map(|h| h.entry.mtime).max().unwrap_or(0);
                let mut remote_newest = detail
                    .files
                    .iter()
                    .filter(|f| matcher.is_match(&f.path))
                    .map(|f| f.mtime)
                    .max()
                    .unwrap_or(detail.snapshot.created_at);
                // A restored checkpoint carries old file times but was chosen just now.
                if matches!(detail.snapshot.kind, SnapshotKind::Restore | SnapshotKind::Manual) {
                    remote_newest = remote_newest.max(detail.snapshot.created_at);
                }
                // A save begun here only after the server had one is no progress to keep, even when
                // it is newer: a game just bought on Steam after playing it in AnkerGames starts in
                // a new Proton prefix.
                let fresh = base.is_none() && save_born(src).is_some_and(|t| t > detail.snapshot.created_at);
                status.state = SourceState::Conflict;
                if !fresh && local_newest >= remote_newest {
                    let label = format!("Conflict resolved: kept the newer save from {}", cfg.device_name);
                    let snap = self
                        .upload(client, src, &mut game, &local, &matcher, &report, SnapshotKind::Auto, Some(label), true, remote_digest.as_deref())
                        .await?;
                    self.remember(&src.id, &game.id, Some(snap.id.clone()), local_digest);
                    status.message = Some("Both sides changed; this device had the newer save. The other one is kept in the history.".into());
                } else {
                    let label = if fresh {
                        format!("Conflict: new save from {} (kept for safety)", cfg.device_name)
                    } else {
                        format!("Conflict: older save from {} (kept for safety)", cfg.device_name)
                    };
                    self.upload(client, src, &mut game, &local, &matcher, &report, SnapshotKind::Conflict, Some(label), false, None).await?;
                    if mode == SyncMode::Sync {
                        let digest = self.download(client, src, &detail, &local, &matcher, &converted).await?;
                        self.remember(&src.id, &game.id, Some(detail.snapshot.id.clone()), digest);
                    } else {
                        self.remember(&src.id, &game.id, None, local_digest);
                    }
                    status.message = Some(if fresh {
                        "This save was started after the server had one, so the server's save stays. This device's save was kept as a conflict checkpoint.".into()
                    } else {
                        "Both sides changed; another device had the newer save. This device's save was kept as a conflict checkpoint.".into()
                    });
                }
                let _ = client
                    .report("conflict", Some(&game.id), &format!("Conflict on {} ({}) resolved, nothing lost", cfg.device_name, src.label))
                    .await;
                Ok(Some(game))
            }
        }
    }

    /// This source's own save file in its format: the group, the file and its content.
    async fn own_save(fmt: &SaveFormat, local: &[Hashed]) -> Option<(convert::Group, Hashed, Vec<u8>)> {
        let h = local
            .iter()
            .filter(|h| convert::group_of(&h.entry.path, h.entry.size).is_some_and(|g| fmt.same_family(g)))
            .max_by_key(|h| h.entry.mtime)?
            .clone();
        let group = convert::group_of(&h.entry.path, h.entry.size)?;
        let path = h.file.abs.clone();
        let data = tokio::task::spawn_blocking(move || std::fs::read(path)).await.ok()?.ok()?;
        Some((group, h, data))
    }

    /// True when this source's save was never written (all 0xFF or 0x00), or there is none.
    async fn local_is_blank(&self, src: &DetectedSource, local: &[Hashed]) -> bool {
        let Some(fmt) = &src.format else { return false };
        match Self::own_save(fmt, local).await {
            Some((group, _, data)) => convert::N64Save::decode(group, &data).is_none_or(|s| s.is_blank()),
            None => true,
        }
    }

    /// The newest save in another format in this checkpoint, converted to this source's format.
    /// Returns its entry (as if it were in the checkpoint) and its content.
    async fn convert_for(
        &self,
        client: &Client,
        src: &DetectedSource,
        fmt: &SaveFormat,
        detail: &SnapshotDetail,
        matcher: &Matcher,
        local: &[Hashed],
    ) -> Result<Option<(FileEntry, Vec<u8>)>> {
        let Some((from, f)) = detail
            .files
            .iter()
            .filter(|f| !matcher.is_match(&f.path))
            .filter_map(|f| convert::group_of(&f.path, f.size).map(|g| (g, f)))
            .max_by_key(|(_, f)| f.mtime)
        else {
            return Ok(None);
        };
        let data = client.get_blob(&f.hash).await?;
        if blake3::hash(&data).to_hex().as_str() != f.hash {
            return Err(anyhow!("corrupted download for {}", f.path));
        }
        let Some(save) = convert::N64Save::decode(from, &data).filter(|s| !s.is_blank()) else { return Ok(None) };
        let own = Self::own_save(fmt, local).await;
        let (path, out) = match fmt {
            SaveFormat::N64Recomp { file, kind } => {
                let Some(kind) = kind.or_else(|| save.kind()) else {
                    tracing::warn!("{}: cannot tell which N64 save type the recomp uses", src.identity.title);
                    return Ok(None);
                };
                let Some(out) = save.to_recomp(kind) else { return Ok(None) };
                (format!("<recomp>/{file}.bin"), out)
            }
            // RetroArch's .srm also holds Controller Paks: only into one that is there already.
            SaveFormat::N64Srm => {
                let Some((_, h, base)) = own else { return Ok(None) };
                let out = save.into_srm(&base).unwrap_or(base);
                (h.entry.path.clone(), out)
            }
        };
        let entry = FileEntry { path, size: out.len() as u64, hash: blake3::hash(&out).to_hex().to_string(), mtime: f.mtime };
        Ok(Some((entry, out)))
    }

    /// Makes the other formats' files in `files` again from this source's save (`local`), so the
    /// next checkpoint has the same save in every format. Their contents go up as new blobs.
    async fn convert_others(&self, client: &Client, fmt: &SaveFormat, local: &[Hashed], files: &mut [FileEntry]) -> Result<()> {
        let Some((from, own, data)) = Self::own_save(fmt, local).await else { return Ok(()) };
        for f in files.iter_mut() {
            let Some(to) = convert::group_of(&f.path, f.size) else { continue };
            let base = client.get_blob(&f.hash).await?;
            let Some(out) = convert::convert(from, &data, to, Some(&base)) else { continue };
            let hash = blake3::hash(&out).to_hex().to_string();
            let size = out.len() as u64;
            if client.missing_blobs(vec![hash.clone()]).await?.contains(&hash) {
                client.put_blob(&hash, out).await?;
            }
            tracing::info!("converted {} into {}", own.entry.path, f.path);
            *f = FileEntry { path: f.path.clone(), size, hash, mtime: own.entry.mtime };
        }
        Ok(())
    }

    async fn collect_hashed(&self, src: &DetectedSource) -> Result<Vec<Hashed>> {
        let src2 = src.clone();
        let files = tokio::task::spawn_blocking(move || src2.collect()).await??;
        let cache: HashMap<String, HashEntry> = {
            let st = self.state.lock().unwrap();
            files
                .iter()
                .filter_map(|f| {
                    let key = f.abs.to_string_lossy().into_owned();
                    st.hashes.get(&key).filter(|h| h.size == f.size && h.mtime == f.mtime).map(|h| (key, h.clone()))
                })
                .collect()
        };
        let hashed = tokio::task::spawn_blocking(move || -> Result<Vec<Hashed>> {
            files
                .into_iter()
                .map(|file| {
                    let key = file.abs.to_string_lossy().into_owned();
                    let hash = match cache.get(&key) {
                        Some(h) => h.hash.clone(),
                        None => hash_file(&file.abs)?,
                    };
                    let entry = FileEntry { path: file.canonical.clone(), size: file.size, hash, mtime: file.mtime };
                    Ok(Hashed { file, entry })
                })
                .collect()
        })
        .await??;
        let mut st = self.state.lock().unwrap();
        for h in &hashed {
            st.hashes.insert(
                h.file.abs.to_string_lossy().into_owned(),
                HashEntry { size: h.entry.size, mtime: h.entry.mtime, hash: h.entry.hash.clone() },
            );
        }
        Ok(hashed)
    }

    fn prune_hash_cache(&self, _statuses: &[SourceStatus]) {
        let mut st = self.state.lock().unwrap();
        if st.hashes.len() > 200_000 {
            st.hashes.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn upload(
        &self,
        client: &Client,
        src: &DetectedSource,
        game: &mut Game,
        local: &[Hashed],
        matcher: &Matcher,
        report: &SourceReport,
        kind: SnapshotKind,
        label: Option<String>,
        make_head: bool,
        based_on: Option<&str>,
    ) -> Result<Snapshot> {
        self.progress(Some(format!("Uploading {}", game.title)));
        // Upload missing file contents first.
        let mut hashes: Vec<String> = local.iter().map(|h| h.entry.hash.clone()).collect();
        hashes.sort();
        hashes.dedup();
        let missing: HashSet<String> = client.missing_blobs(hashes).await?.into_iter().collect();
        let mut done = HashSet::new();
        for h in local {
            if !missing.contains(&h.entry.hash) || !done.insert(h.entry.hash.clone()) {
                continue;
            }
            let path = h.file.abs.clone();
            let data = tokio::task::spawn_blocking(move || std::fs::read(path)).await??;
            if blake3::hash(&data).to_hex().as_str() != h.entry.hash {
                return Err(anyhow!("{} changed while syncing, will retry", h.file.abs.display()));
            }
            client.put_blob(&h.entry.hash, data).await?;
        }

        for _ in 0..4 {
            // Keep files of other sources (other emulators/launchers of the same game).
            let mut files: Vec<FileEntry> = match &game.head {
                Some(head) => client.snapshot(&game.id, head).await?.files.into_iter().filter(|f| !matcher.is_match(&f.path)).collect(),
                None => Vec::new(),
            };
            // The same save in other formats (a recomp's and an emulator's): made again from this one.
            if let Some(fmt) = &src.format {
                self.convert_others(client, fmt, local, &mut files).await?;
            }
            files.extend(local.iter().map(|h| h.entry.clone()));
            let req = CreateSnapshotRequest {
                parent: game.head.clone(),
                files,
                kind,
                label: label.clone(),
                source: Some(report.clone()),
                make_head,
            };
            match client.create_snapshot(&game.id, &req).await {
                Ok(snap) => {
                    if make_head {
                        game.head = Some(snap.id.clone());
                    }
                    return Ok(snap);
                }
                Err(ApiError::Conflict { head }) => {
                    tracing::info!("{}: head moved, retrying", src.identity.title);
                    game.head = head;
                    // Another device saved this game at the same moment. Fine when it changed
                    // other files; when it changed this save too, decide again instead of
                    // writing over it.
                    let now = match &game.head {
                        Some(h) => manifest_digest(client.snapshot(&game.id, h).await?.files.iter().filter(|f| matcher.is_match(&f.path))),
                        None => manifest_digest([]),
                    };
                    if now != based_on.map_or_else(|| manifest_digest([]), str::to_string) {
                        return Err(HeadMoved(game.id.clone()).into());
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(anyhow!("the save kept changing on the server, try again"))
    }

    /// Writes the owned part of a checkpoint to disk. Returns the digest of what is now local.
    async fn download(
        &self,
        client: &Client,
        src: &DetectedSource,
        detail: &SnapshotDetail,
        local: &[Hashed],
        matcher: &Matcher,
        converted: &Converted,
    ) -> Result<String> {
        self.progress(Some(format!("Downloading {}", src.identity.title)));
        let wanted: Vec<FileEntry> = detail.files.iter().filter(|f| matcher.is_match(&f.path)).cloned().collect();
        let local_by_path: HashMap<&str, &Hashed> = local.iter().map(|h| (h.entry.path.as_str(), h)).collect();
        let mut resolver = CiResolver::new(src.case_insensitive);
        let mut written = Vec::new();

        for f in &wanted {
            if local_by_path.get(f.path.as_str()).is_some_and(|h| h.entry.hash == f.hash) {
                continue;
            }
            let target = match local_by_path.get(f.path.as_str()) {
                Some(h) => h.file.abs.clone(),
                None => fsglob::to_local(&src.roots, &f.path, &mut resolver)
                    .with_context(|| format!("cannot place {} on this device", f.path))?,
            };
            let data = match converted.blobs.get(&f.hash) {
                Some(d) => d.clone(),
                None => client.get_blob(&f.hash).await?,
            };
            if blake3::hash(&data).to_hex().as_str() != f.hash {
                return Err(anyhow!("corrupted download for {}", f.path));
            }
            let mtime = f.mtime;
            let t = target.clone();
            tokio::task::spawn_blocking(move || write_atomic(&t, &data, mtime)).await??;
            written.push((target, f.clone()));
        }
        // Remove files that no longer exist in the checkpoint (only inside this source). Not after
        // a conversion: the checkpoint has nothing of this source then, only the converted save.
        if converted.blobs.is_empty() {
            let written_paths: Vec<&Path> = written.iter().map(|(p, _)| p.as_path()).collect();
            for path in stale_files(local, &wanted, &written_paths, src.case_insensitive) {
                if let Err(e) = std::fs::remove_file(path) {
                    tracing::warn!("could not remove {}: {e}", path.display());
                }
            }
        }
        let mut st = self.state.lock().unwrap();
        for (path, f) in written {
            let mtime = std::fs::metadata(&path).map(|m| fsglob::mtime_ms(&m)).unwrap_or(f.mtime);
            st.hashes.insert(path.to_string_lossy().into_owned(), HashEntry { size: f.size, mtime, hash: f.hash.clone() });
        }
        Ok(manifest_digest(&wanted))
    }
}

/// Local files a download removes: those the checkpoint no longer has. Where case does not count
/// (Windows, a Proton prefix), `Save.dat` here is `save.dat` in the checkpoint, and a file just
/// written always stays.
fn stale_files<'a>(local: &'a [Hashed], wanted: &[FileEntry], written: &[&Path], case_insensitive: bool) -> Vec<&'a Path> {
    let key = |p: &str| if case_insensitive { p.to_lowercase() } else { p.to_string() };
    let wanted: HashSet<String> = wanted.iter().map(|f| key(&f.path)).collect();
    local
        .iter()
        .filter(|h| !wanted.contains(&key(&h.entry.path)) && !written.contains(&h.file.abs.as_path()))
        .map(|h| h.file.abs.as_path())
        .collect()
}

pub fn hash_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let mut h = blake3::Hasher::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().to_hex().to_string())
}

fn write_atomic(target: &Path, data: &[u8], mtime_ms: i64) -> Result<()> {
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp_name = target.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    tmp_name.push(fsglob::TEMP_SUFFIX);
    let tmp = target.with_file_name(tmp_name);
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        if mtime_ms > 0 {
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_millis(mtime_ms as u64);
            let _ = f.set_times(std::fs::FileTimes::new().set_modified(t));
        }
    }
    std::fs::rename(&tmp, target)?;
    Ok(())
}

/// Folders to watch for a source: the fixed part of each pattern, never a whole root like AppData.
fn watch_dirs_of(src: &DetectedSource) -> Vec<std::path::PathBuf> {
    adapters::static_dirs(src)
}

/// When the oldest folder of a source's save was made, in ms. `None` when it has none or the
/// file system does not keep that time.
fn save_born(src: &DetectedSource) -> Option<i64> {
    let born = |d: &Path| {
        let t = std::fs::metadata(d).and_then(|m| m.created()).ok()?;
        Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
    };
    adapters::static_dirs(src).iter().map(|d| born(d)).collect::<Option<Vec<_>>>()?.into_iter().min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Two engines on one device, as the desktop app and the Steam Deck plugin's agent.
    fn two_apps() -> (Arc<Engine>, Arc<Engine>, std::path::PathBuf) {
        // Its own folder per test: tests run at the same time, often in the same millisecond.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("savesync-two-apps-{}-{n}", std::process::id()));
        let paths = AppPaths { config_file: dir.join("config.toml"), state_file: dir.join("state.json"), cache_dir: dir.join("cache") };
        (Engine::load(paths.clone()).unwrap(), Engine::load(paths).unwrap(), dir)
    }

    fn hashed(canonical: &str, abs: &str) -> Hashed {
        let entry = FileEntry { path: canonical.into(), size: 1, hash: "h".into(), mtime: 0 };
        Hashed { file: fsglob::LocalFile { canonical: canonical.into(), abs: abs.into(), size: 1, mtime: 0 }, entry }
    }

    fn entry(canonical: &str) -> FileEntry {
        FileEntry { path: canonical.into(), size: 1, hash: "h".into(), mtime: 0 }
    }

    #[test]
    fn a_download_removes_only_what_the_checkpoint_dropped() {
        let local = [hashed("<save>/slot1", "/s/slot1"), hashed("<save>/old", "/s/old")];
        let stale = stale_files(&local, &[entry("<save>/slot1")], &[], false);
        assert_eq!(stale, [Path::new("/s/old")]);
    }

    #[test]
    fn a_download_keeps_a_save_that_differs_only_in_case() {
        // In a Proton prefix the game wrote Save.dat; the checkpoint from Windows says save.dat.
        // The new content went into Save.dat, so it must not be removed right after.
        let local = [hashed("<winAppData>/Game/Save.dat", "/pfx/Game/Save.dat")];
        let wanted = [entry("<winAppData>/Game/save.dat")];
        assert!(stale_files(&local, &wanted, &[], true).is_empty());
        let written = [Path::new("/pfx/Game/Save.dat")];
        assert!(stale_files(&local, &wanted, &written, false).is_empty(), "a file just written stays");
        assert_eq!(stale_files(&local, &wanted, &[], false).len(), 1, "where case counts, it is another file");
    }

    #[test]
    fn a_save_folder_knows_when_it_was_made() {
        let (_, _, dir) = two_apps();
        let before = now_ms() - 1000;
        let save = dir.join("save");
        std::fs::create_dir_all(&save).unwrap();
        let mut roots = fsglob::RootMap::new();
        roots.insert("<custom>".into(), save.clone());
        let src = DetectedSource {
            id: "s".into(),
            identity: GameIdentity::default(),
            kind: "custom".into(),
            label: "Custom folder".into(),
            display_root: String::new(),
            roots,
            patterns: vec!["<custom>".into()],
            case_insensitive: false,
            default_mode: SyncMode::Sync,
            potential: false,
            format: None,
        };
        if std::fs::metadata(&save).unwrap().created().is_ok() {
            assert!(save_born(&src).is_some_and(|t| t > before));
        }
        std::fs::remove_dir_all(&save).unwrap();
        assert_eq!(save_born(&src), None, "no folder, no time");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_from_both_apps_are_kept() {
        let (a, b, dir) = two_apps();
        a.update_config(|c| c.paused = true).unwrap();
        // b still has the config from before a paused, and changes something else.
        b.update_config(|c| c.device_name = "Steam Deck".into()).unwrap();
        let on_disk = a.paths.load_config().unwrap();
        assert!(on_disk.paused, "b kept a's change");
        assert_eq!(on_disk.device_name, "Steam Deck");
        assert!(b.config().paused);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn only_one_app_syncs_at_a_time() {
        let (a, b, dir) = two_apps();
        let held = a.device_lock().await.unwrap();
        let waiting = tokio::time::timeout(Duration::from_millis(1200), b.device_lock()).await;
        assert!(waiting.is_err(), "b waits while a syncs");
        assert_eq!(b.status().progress.as_deref(), Some("Waiting for SaveSync in another app on this device…"));
        drop(held);
        let got = tokio::time::timeout(Duration::from_secs(3), b.device_lock()).await;
        assert!(got.is_ok_and(|l| l.is_ok()), "b syncs once a is done");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_sync_starts_from_what_the_other_app_wrote() {
        let (a, b, dir) = two_apps();
        a.update_config(|c| {
            c.server_url = Some("http://nas:7283".into());
            c.token = Some("t".into());
        })
        .unwrap();
        a.remember("src", "game", Some("snap".into()), "digest".into());
        a.save_state();
        assert!(!b.config().is_paired());
        b.reload();
        assert!(b.config().is_paired() && b.status().paired);
        let m = b.memory("src");
        assert_eq!((m.game_id.as_deref(), m.base_snapshot.as_deref()), (Some("game"), Some("snap")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
