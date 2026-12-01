use crate::store::BlobStore;
use anyhow::Result;
use rusqlite::Connection;
use savesync_core::model::{Retention, Settings};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use tokio::sync::mpsc;

/// Everything configurable through environment variables (see docker-compose.yml).
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind: SocketAddr,
    pub data: PathBuf,
    pub web: PathBuf,
    pub defaults: Settings,
    /// Allow internet access for covers, game names and the save-location database.
    pub metadata: bool,
    pub steamgriddb_key: Option<String>,
    pub admin_password: Option<String>,
    pub ludusavi_url: String,
    /// Only for tests: a fake Steam instead of steampowered.com.
    pub steam_base: Option<String>,
    /// The address people reach the server at, e.g. `https://saves.example.com`. Optional: the
    /// server reads it from the reverse proxy's headers otherwise.
    pub public_url: Option<String>,
    /// A path the server lives under when the reverse proxy does not strip it, e.g. `/savesync`.
    pub base_path: String,
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn env_bool(key: &str, default: bool) -> bool {
    env(key).map(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes" | "on")).unwrap_or(default)
}

fn env_u32(key: &str, default: u32) -> u32 {
    env(key).and_then(|v| v.parse().ok()).unwrap_or(default)
}

impl ServerConfig {
    pub fn from_env() -> Self {
        let port = env_u32("SAVESYNC_PORT", savesync_core::DEFAULT_SERVER_PORT as u32) as u16;
        let bind = env("SAVESYNC_BIND").and_then(|b| b.parse().ok()).unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], port)));
        let d = Retention::default();
        ServerConfig {
            bind,
            data: env("SAVESYNC_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("./data")),
            web: env("SAVESYNC_WEB").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("./web/dist")),
            defaults: Settings {
                server_name: env("SAVESYNC_NAME").unwrap_or_else(|| "SaveSync".into()),
                retention: Retention {
                    keep_last: env_u32("SAVESYNC_KEEP_LAST", d.keep_last),
                    keep_daily: env_u32("SAVESYNC_KEEP_DAILY", d.keep_daily),
                    keep_weekly: env_u32("SAVESYNC_KEEP_WEEKLY", d.keep_weekly),
                },
                mirror: env_bool("SAVESYNC_MIRROR", true),
            },
            metadata: env_bool("SAVESYNC_METADATA", true),
            steamgriddb_key: env("SAVESYNC_STEAMGRIDDB_KEY"),
            admin_password: env("SAVESYNC_ADMIN_PASSWORD"),
            ludusavi_url: env("SAVESYNC_LUDUSAVI_URL").unwrap_or_else(|| savesync_core::ludusavi::MANIFEST_URL.into()),
            steam_base: env("SAVESYNC_STEAM_BASE"),
            public_url: env("SAVESYNC_PUBLIC_URL").map(|u| u.trim_end_matches('/').to_string()),
            base_path: env("SAVESYNC_BASE_PATH")
                .map(|p| format!("/{}", p.trim_matches('/')))
                .filter(|p| p != "/")
                .unwrap_or_default(),
        }
    }
}

/// The compact Ludusavi index, ready to serve.
pub struct LudusaviCache {
    pub bytes: Arc<Vec<u8>>,
    pub etag: String,
    pub games: u32,
    pub fetched_at: i64,
}

pub struct AppState {
    db: Mutex<Connection>,
    pub cfg: ServerConfig,
    pub blobs: BlobStore,
    pub http: reqwest::Client,
    pub ludusavi: RwLock<Option<LudusaviCache>>,
    /// Game ids whose metadata (title/cover) should be looked up.
    pub meta_tx: mpsc::UnboundedSender<String>,
    /// Game ids whose head changed (retention + mirror).
    pub changed_tx: mpsc::UnboundedSender<String>,
    pub steam: crate::steam::Steam,
    pub oidc: crate::oidc::Oidc,
    /// Covers from the RecompLauncher catalog, by game.
    pub catalog: RwLock<Option<crate::catalog::Covers>>,
    /// Writing a blob holds it shared, the cleanup exclusively: so the cleanup never deletes a
    /// file that is being stored at the same moment.
    blob_gate: RwLock<()>,
}

pub type Shared = Arc<AppState>;

impl AppState {
    pub fn new(cfg: ServerConfig) -> Result<(Shared, mpsc::UnboundedReceiver<String>, mpsc::UnboundedReceiver<String>)> {
        std::fs::create_dir_all(&cfg.data)?;
        let conn = crate::db::open(&cfg.data.join("savesync.db"))?;
        let blobs = BlobStore::new(cfg.data.join("blobs"))?;
        let http = reqwest::Client::builder()
            .user_agent(concat!("SaveSync/", env!("CARGO_PKG_VERSION"), " (+https://github.com/savesync-app/savesync)"))
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(300))
            .build()?;
        let (meta_tx, meta_rx) = mpsc::unbounded_channel();
        let (changed_tx, changed_rx) = mpsc::unbounded_channel();
        let steam = crate::steam::Steam::new(cfg.steam_base.as_deref())?;
        let state = Arc::new(AppState {
            db: Mutex::new(conn),
            cfg,
            blobs,
            http,
            ludusavi: RwLock::new(None),
            meta_tx,
            changed_tx,
            steam,
            oidc: Default::default(),
            catalog: RwLock::new(None),
            blob_gate: RwLock::new(()),
        });
        Ok((state, meta_rx, changed_rx))
    }

    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Stores a file's content and lists it in the database. Blocking: run it off the async threads.
    pub fn store_blob(&self, hash: &str, data: &[u8]) -> Result<u64> {
        let _gate = self.blob_gate.read().unwrap_or_else(|p| p.into_inner());
        let stored = self.blobs.put(hash, data)?;
        crate::db::blob_insert(&self.db(), hash, data.len() as u64, stored)?;
        Ok(stored)
    }

    /// Held while the cleanup decides and deletes, see `blob_gate`.
    pub fn blob_cleanup(&self) -> std::sync::RwLockWriteGuard<'_, ()> {
        self.blob_gate.write().unwrap_or_else(|p| p.into_inner())
    }

    pub fn settings(&self) -> Settings {
        crate::db::settings(&self.db(), &self.cfg.defaults).unwrap_or_else(|_| self.cfg.defaults.clone())
    }
}
