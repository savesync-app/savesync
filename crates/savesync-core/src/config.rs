//! Device-side configuration. The CLI agent, the desktop app and the Steam Deck
//! plugin share one config file per machine, so pairing once is enough.

use crate::model::SyncMode;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default)]
    pub server_url: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default = "default_device_name")]
    pub device_name: String,
    /// Full sync interval; file changes trigger a sync sooner.
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,
    /// Watch save folders and sync shortly after a game wrote its save.
    #[serde(default = "yes")]
    pub watch: bool,
    #[serde(default)]
    pub paused: bool,
    /// The apps' language (`de`, `en`, …). None: the system's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Per-source override of the sync mode, keyed by the source id.
    #[serde(default)]
    pub source_modes: BTreeMap<String, SyncMode>,
    /// Folders the user added by hand.
    #[serde(default)]
    pub custom: Vec<CustomSource>,
    /// Extra Wine prefixes (folders containing `drive_c`).
    #[serde(default)]
    pub extra_prefixes: Vec<PathBuf>,
    /// Game library folders per launcher (`hydra`, `ankergames`, …), used to
    /// attribute games to a launcher and to find saves inside the game folder.
    #[serde(default)]
    pub library_dirs: BTreeMap<String, Vec<PathBuf>>,
    /// Extra emulator data folders (portable installs etc.), e.g. a yuzu-style `user` folder.
    #[serde(default)]
    pub emulator_dirs: Vec<PathBuf>,
    /// Extra RetroArch `saves` folders.
    #[serde(default)]
    pub retroarch_dirs: Vec<PathBuf>,
    /// Adapters to skip entirely (`steam`, `switch`, `pc`, `recomp`, `retroarch`).
    #[serde(default)]
    pub disabled_adapters: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CustomSource {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
    #[serde(default = "default_system")]
    pub system: String,
    /// Optional glob relative to `path`, default: everything.
    #[serde(default)]
    pub pattern: Option<String>,
}

fn default_device_name() -> String {
    hostname().unwrap_or_else(|| "My device".into())
}
fn default_interval() -> u32 {
    15
}
fn default_system() -> String {
    "pc".into()
}
fn yes() -> bool {
    true
}

impl Default for AgentConfig {
    fn default() -> Self {
        toml::from_str("").expect("defaults")
    }
}

impl AgentConfig {
    pub fn is_paired(&self) -> bool {
        self.server_url.is_some() && self.token.is_some()
    }
}

pub fn hostname() -> Option<String> {
    if let Ok(h) = std::env::var("COMPUTERNAME") {
        return Some(h);
    }
    if let Ok(h) = std::fs::read_to_string("/etc/hostname") {
        let h = h.trim();
        if !h.is_empty() {
            return Some(if h == "steamdeck" { "Steam Deck".into() } else { h.to_string() });
        }
    }
    std::env::var("HOSTNAME").ok()
}

/// `windows`, `linux`, `steamdeck`, `macos`
pub fn platform() -> String {
    if cfg!(windows) {
        return "windows".into();
    }
    if cfg!(target_os = "macos") {
        return "macos".into();
    }
    if is_steam_deck() {
        return "steamdeck".into();
    }
    "linux".into()
}

pub fn is_steam_deck() -> bool {
    std::fs::read_to_string("/etc/os-release").map(|s| s.contains("ID=steamos")).unwrap_or(false)
        || std::fs::read_to_string("/sys/devices/virtual/dmi/id/board_vendor")
            .map(|s| s.trim() == "Valve")
            .unwrap_or(false)
}

/// Where config, state and caches live on this machine.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_file: PathBuf,
    pub state_file: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    pub fn detect() -> Self {
        if let Ok(dir) = std::env::var("SAVESYNC_HOME") {
            let dir = PathBuf::from(dir);
            return AppPaths { config_file: dir.join("config.toml"), state_file: dir.join("state.json"), cache_dir: dir.join("cache") };
        }
        let config = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("savesync");
        let data = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("savesync");
        let cache = dirs::cache_dir().unwrap_or_else(|| data.clone()).join("savesync");
        AppPaths { config_file: config.join("config.toml"), state_file: data.join("state.json"), cache_dir: cache }
    }

    pub fn load_config(&self) -> Result<AgentConfig> {
        match std::fs::read_to_string(&self.config_file) {
            Ok(s) => toml::from_str(&s).with_context(|| format!("invalid config {}", self.config_file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AgentConfig::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_config(&self, cfg: &AgentConfig) -> Result<()> {
        let text = format!(
            "# SaveSync device configuration. Usually managed by the app; safe to edit by hand.\n{}",
            toml::to_string_pretty(cfg)?
        );
        write_private(&self.config_file, text.as_bytes())
    }
}

/// Atomic write; on Unix the file is only readable by the user (it holds the device token).
pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Its own name per process, as several apps on a device may write at once.
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn normalize_server_url(input: &str) -> String {
    let mut s = input.trim().trim_end_matches('/').to_string();
    if !s.starts_with("http://") && !s.starts_with("https://") {
        s = format!("http://{s}");
    }
    // "nas" or "192.168.1.5" without a port: use the default port.
    let host_part = s.splitn(2, "://").nth(1).unwrap_or("");
    let host = host_part.split('/').next().unwrap_or("");
    let has_port = host.rsplit_once(':').map(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).unwrap_or(false);
    if !has_port && !host.contains(']') && s.starts_with("http://") {
        let (scheme, rest) = s.split_once("://").unwrap();
        let (h, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, String::new()));
        s = format!("{scheme}://{h}:{}{path}", crate::DEFAULT_SERVER_PORT);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_url_normalization() {
        assert_eq!(normalize_server_url("nas"), "http://nas:7283");
        assert_eq!(normalize_server_url("192.168.1.5:9000/"), "http://192.168.1.5:9000");
        assert_eq!(normalize_server_url("https://saves.example.com"), "https://saves.example.com");
        assert_eq!(normalize_server_url("http://nas/savesync"), "http://nas:7283/savesync");
    }

    #[test]
    fn default_config_parses() {
        let c = AgentConfig::default();
        assert_eq!(c.interval_minutes, 15);
        assert!(c.watch);
        assert!(!c.is_paired());
    }
}
