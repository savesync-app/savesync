//! Types that travel over the wire between devices, the server and the UIs.
//! Keep this file in sync with `web/src/lib/types.ts`.

use serde::{Deserialize, Serialize};

pub const API_VERSION: u32 = 1;

/// One file inside a checkpoint. `path` is *canonical*: it starts with a root
/// token such as `<winAppData>` or `<save>` so the same save maps to the same
/// path on Windows, inside a Proton prefix and on Linux.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    /// BLAKE3, lowercase hex.
    pub hash: String,
    /// Modification time in unix milliseconds.
    #[serde(default)]
    pub mtime: i64,
}

/// Order-independent fingerprint of a file list (paths + content hashes).
pub fn manifest_digest<'a>(files: impl IntoIterator<Item = &'a FileEntry>) -> String {
    let mut lines: Vec<(&str, &str)> = files.into_iter().map(|f| (f.path.as_str(), f.hash.as_str())).collect();
    lines.sort_unstable();
    let mut h = blake3::Hasher::new();
    for (path, hash) in lines {
        h.update(path.as_bytes());
        h.update(&[0]);
        h.update(hash.as_bytes());
        h.update(b"\n");
    }
    h.finalize().to_hex().to_string()
}

pub fn is_valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// How a source on one device takes part in syncing.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default, Hash)]
#[serde(rename_all = "lowercase")]
pub enum SyncMode {
    /// Upload new saves and download newer ones from other devices.
    #[default]
    Sync,
    /// Only upload (versioned backup). Used for Steam Cloud games by default.
    Backup,
    /// Ignore this source.
    Off,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotKind {
    /// Created automatically after a save changed.
    #[default]
    Auto,
    /// Created on request ("checkpoint now").
    Manual,
    /// Created by restoring an older checkpoint.
    Restore,
    /// The losing side of a conflict, kept so nothing is ever lost.
    Conflict,
    /// Uploaded by hand (zip import).
    Import,
}

impl SnapshotKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            SnapshotKind::Auto => "auto",
            SnapshotKind::Manual => "manual",
            SnapshotKind::Restore => "restore",
            SnapshotKind::Conflict => "conflict",
            SnapshotKind::Import => "import",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "manual" => SnapshotKind::Manual,
            "restore" => SnapshotKind::Restore,
            "conflict" => SnapshotKind::Conflict,
            "import" => SnapshotKind::Import,
            _ => SnapshotKind::Auto,
        }
    }
}

/// How many checkpoints to keep. Pinned checkpoints and the current one are always kept.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Retention {
    /// Always keep the newest N checkpoints.
    pub keep_last: u32,
    /// Additionally keep the newest checkpoint of each of the last N days.
    pub keep_daily: u32,
    /// Additionally keep the newest checkpoint of each of the last N weeks.
    pub keep_weekly: u32,
}

impl Default for Retention {
    fn default() -> Self {
        Retention { keep_last: 3, keep_daily: 7, keep_weekly: 4 }
    }
}

/// What a device knows about a game it found locally.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GameIdentity {
    /// Matching keys, e.g. `steam:1145360`, `switch:0100F2C0115B6000`,
    /// `title:n64:the legend of zelda majoras mask`. Any shared key merges two games.
    pub keys: Vec<String>,
    pub title: String,
    /// `pc`, `switch`, `switch2`, `n64`, `x360`, `ps2`, `snes`, …
    pub system: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam_appid: Option<u32>,
    /// Whether the title is only a placeholder ("Switch 0100…") the server may improve.
    #[serde(default)]
    pub title_is_guess: bool,
}

/// A place on a device where a game's saves live.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceReport {
    /// Stable id of the source on that device.
    pub local_id: String,
    /// `steam`, `steam-cloud`, `steam-emu`, `eden`, `ryujinx`, `recomp`, `retroarch`, `wine`, `pc`, `custom`, …
    pub kind: String,
    /// Human label such as "Eden" or "Steam (Proton)".
    pub label: String,
    /// Where the saves live on that device (for display only).
    pub root: String,
    pub mode: SyncMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceInfo {
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub local_id: String,
    pub kind: String,
    pub label: String,
    pub root: String,
    pub mode: SyncMode,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub system: String,
    pub keys: Vec<String>,
    #[serde(default)]
    pub steam_appid: Option<u32>,
    pub head: Option<String>,
    pub head_size: u64,
    pub head_files: u32,
    pub created_at: i64,
    pub updated_at: i64,
    pub snapshot_count: u32,
    /// Cache-busting version of the cover, `None` if there is no cover yet.
    pub cover: Option<i64>,
    pub retention: Option<Retention>,
    pub sources: Vec<SourceInfo>,
    pub last_device: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub id: String,
    pub game_id: String,
    pub parent: Option<String>,
    pub created_at: i64,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    pub source_kind: Option<String>,
    pub source_label: Option<String>,
    pub kind: SnapshotKind,
    pub label: Option<String>,
    pub pinned: bool,
    pub file_count: u32,
    pub total_size: u64,
    pub digest: String,
    pub is_head: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotDetail {
    #[serde(flatten)]
    pub snapshot: Snapshot,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub created_at: i64,
    pub last_seen: i64,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Activity {
    pub id: i64,
    pub at: i64,
    /// `upload`, `download`, `conflict`, `restore`, `prune`, `pair`, `merge`, `error`
    pub kind: String,
    pub game_id: Option<String>,
    pub game_title: Option<String>,
    pub device_name: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    pub server_name: String,
    pub retention: Retention,
    /// Keep a plain, browsable copy of every game's current save in `<data>/library`.
    pub mirror: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { server_name: "SaveSync".into(), retention: Retention::default(), mirror: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Stats {
    pub games: u32,
    pub snapshots: u32,
    pub devices: u32,
    pub blobs: u32,
    /// Bytes on disk (compressed, deduplicated).
    pub stored_bytes: u64,
    /// Sum of all current saves.
    pub current_bytes: u64,
    pub data_dir: String,
    pub ludusavi_games: u32,
}

/// The server's link to a Steam account, which brings in newer saves from Steam Cloud.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SteamStatus {
    /// `off`, `waiting` (a QR code waits for the Steam app), `connected` or `expired`.
    pub state: String,
    pub account: Option<String>,
    /// The QR code to scan, as SVG, while `waiting`.
    pub qr_svg: Option<String>,
    pub checking: bool,
    pub last_check: Option<i64>,
    /// Games on this server that have saves in Steam Cloud.
    pub games: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ServerInfo {
    /// Always "savesync". Tells SaveSync apart from other web servers at the same address.
    #[serde(default)]
    pub app: Option<String>,
    pub name: String,
    pub version: String,
    pub api: u32,
    pub needs_setup: bool,
}

// ---- requests / responses ------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PairRequest {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    pub name: String,
    pub platform: String,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairResponse {
    pub device_id: String,
    pub token: String,
    pub server_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingCode {
    pub code: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveRequest {
    pub identity: GameIdentity,
    pub source: SourceReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSnapshotRequest {
    /// The head this snapshot builds on. The server refuses (409) when the head moved.
    pub parent: Option<String>,
    pub files: Vec<FileEntry>,
    #[serde(default)]
    pub kind: SnapshotKind,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub source: Option<SourceReport>,
    /// `false` stores the snapshot in history without making it current (conflict copies).
    #[serde(default = "yes")]
    pub make_head: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictBody {
    pub error: String,
    pub head: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckBlobsRequest {
    pub hashes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckBlobsResponse {
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportActivity {
    pub kind: String,
    pub game_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpdateGame {
    #[serde(default)]
    pub title: Option<String>,
    /// `Some(None)` clears the override.
    #[serde(default, with = "double_option")]
    pub retention: Option<Option<Retention>>,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub add_keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpdateSnapshot {
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default, with = "double_option")]
    pub label: Option<Option<String>>,
}

/// Distinguishes "field missing" from "field is null".
mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(v: &Option<Option<T>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            None => s.serialize_none(),
            Some(inner) => inner.serialize(s),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_is_order_independent() {
        let a = FileEntry { path: "<save>/a".into(), size: 1, hash: "1".into(), mtime: 0 };
        let b = FileEntry { path: "<save>/b".into(), size: 1, hash: "2".into(), mtime: 5 };
        assert_eq!(manifest_digest([&a, &b]), manifest_digest([&b, &a]));
        assert_ne!(manifest_digest([&a]), manifest_digest([&b]));
    }

    #[test]
    fn update_game_double_option() {
        let u: UpdateGame = serde_json::from_str(r#"{"retention":null}"#).unwrap();
        assert_eq!(u.retention, Some(None));
        let u: UpdateGame = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(u.retention, None);
    }
}
