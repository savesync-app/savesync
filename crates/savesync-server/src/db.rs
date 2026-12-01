//! SQLite storage for metadata. File contents live in the blob store.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};
use savesync_core::model::*;
use savesync_core::now_ms;
use std::collections::HashMap;
use std::path::Path;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS sessions (token_hash TEXT PRIMARY KEY, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, platform TEXT NOT NULL, token_hash TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL, version TEXT
);
CREATE TABLE IF NOT EXISTS pairing_codes (code TEXT PRIMARY KEY, expires_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS games (
    id TEXT PRIMARY KEY, title TEXT NOT NULL, system TEXT NOT NULL, steam_appid INTEGER,
    title_guess INTEGER NOT NULL DEFAULT 0, head TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
    cover_version INTEGER, cover_tried_at INTEGER, retention TEXT, mirror_dir TEXT
);
CREATE TABLE IF NOT EXISTS game_keys (key TEXT PRIMARY KEY, game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE);
CREATE INDEX IF NOT EXISTS game_keys_game ON game_keys(game_id);
CREATE TABLE IF NOT EXISTS sources (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    local_id TEXT NOT NULL, kind TEXT NOT NULL, label TEXT NOT NULL, root TEXT NOT NULL, mode TEXT NOT NULL,
    last_seen INTEGER NOT NULL,
    PRIMARY KEY (game_id, device_id, local_id)
);
CREATE TABLE IF NOT EXISTS snapshots (
    id TEXT PRIMARY KEY, game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE, parent TEXT,
    created_at INTEGER NOT NULL, device_id TEXT, device_name TEXT, source_kind TEXT, source_label TEXT,
    kind TEXT NOT NULL, label TEXT, pinned INTEGER NOT NULL DEFAULT 0, file_count INTEGER NOT NULL,
    total_size INTEGER NOT NULL, digest TEXT NOT NULL, files TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS snapshots_game ON snapshots(game_id, created_at DESC);
CREATE TABLE IF NOT EXISTS blobs (hash TEXT PRIMARY KEY, size INTEGER NOT NULL, stored_size INTEGER NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS activity (
    id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, kind TEXT NOT NULL, game_id TEXT,
    device_name TEXT, message TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS activity_at ON activity(at DESC);
CREATE TABLE IF NOT EXISTS steam_cloud_files (
    appid INTEGER NOT NULL, path TEXT NOT NULL, time INTEGER NOT NULL, listed_size INTEGER NOT NULL,
    hash TEXT NOT NULL, size INTEGER NOT NULL,
    PRIMARY KEY (appid, path)
);
"#;

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;")?;
    conn.execute_batch(SCHEMA)?;
    Ok(conn)
}

pub fn new_id() -> String {
    ulid::Ulid::new().to_string().to_lowercase()
}

// ---- meta ---------------------------------------------------------------------

pub fn meta_get(c: &Connection, key: &str) -> Result<Option<String>> {
    Ok(c.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

pub fn meta_set(c: &Connection, key: &str, value: &str) -> Result<()> {
    c.execute("INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [key, value])?;
    Ok(())
}

pub fn meta_delete(c: &Connection, key: &str) -> Result<()> {
    c.execute("DELETE FROM meta WHERE key = ?1", [key])?;
    Ok(())
}

pub fn settings(c: &Connection, defaults: &Settings) -> Result<Settings> {
    Ok(meta_get(c, "settings")?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| defaults.clone()))
}

// ---- sessions & devices -----------------------------------------------------------

pub fn session_create(c: &Connection, token_hash: &str, ttl_ms: i64) -> Result<()> {
    let now = now_ms();
    c.execute("INSERT INTO sessions VALUES (?1, ?2, ?3)", params![token_hash, now, now + ttl_ms])?;
    c.execute("DELETE FROM sessions WHERE expires_at < ?1", [now])?;
    Ok(())
}

pub fn session_valid(c: &Connection, token_hash: &str) -> Result<bool> {
    Ok(c.query_row("SELECT 1 FROM sessions WHERE token_hash = ?1 AND expires_at > ?2", params![token_hash, now_ms()], |_| Ok(()))
        .optional()?
        .is_some())
}

pub fn session_delete(c: &Connection, token_hash: &str) -> Result<()> {
    c.execute("DELETE FROM sessions WHERE token_hash = ?1", [token_hash])?;
    Ok(())
}

fn device_row(r: &Row) -> rusqlite::Result<Device> {
    Ok(Device { id: r.get(0)?, name: r.get(1)?, platform: r.get(2)?, created_at: r.get(3)?, last_seen: r.get(4)?, version: r.get(5)? })
}

pub fn devices(c: &Connection) -> Result<Vec<Device>> {
    let mut st = c.prepare("SELECT id, name, platform, created_at, last_seen, version FROM devices ORDER BY last_seen DESC")?;
    let rows = st.query_map([], device_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn device_by_token(c: &Connection, token_hash: &str) -> Result<Option<Device>> {
    Ok(c.query_row(
        "SELECT id, name, platform, created_at, last_seen, version FROM devices WHERE token_hash = ?1",
        [token_hash],
        device_row,
    )
    .optional()?)
}

pub fn device_create(c: &Connection, name: &str, platform: &str, version: Option<&str>, token_hash: &str) -> Result<String> {
    let id = new_id();
    let now = now_ms();
    c.execute(
        "INSERT INTO devices(id, name, platform, token_hash, created_at, last_seen, version) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
        params![id, name, platform, token_hash, now, version],
    )?;
    Ok(id)
}

pub fn device_touch(c: &Connection, id: &str) -> Result<()> {
    let now = now_ms();
    c.execute("UPDATE devices SET last_seen = ?2 WHERE id = ?1 AND last_seen < ?3", params![id, now, now - 30_000])?;
    Ok(())
}

pub fn device_rename(c: &Connection, id: &str, name: &str) -> Result<bool> {
    Ok(c.execute("UPDATE devices SET name = ?2 WHERE id = ?1", params![id, name])? > 0)
}

pub fn device_delete(c: &Connection, id: &str) -> Result<bool> {
    Ok(c.execute("DELETE FROM devices WHERE id = ?1", [id])? > 0)
}

pub fn pairing_code_create(c: &Connection, code: &str, expires_at: i64) -> Result<()> {
    c.execute("DELETE FROM pairing_codes WHERE expires_at < ?1", [now_ms()])?;
    c.execute("INSERT OR REPLACE INTO pairing_codes VALUES (?1, ?2)", params![code, expires_at])?;
    Ok(())
}

pub fn pairing_code_consume(c: &Connection, code: &str) -> Result<bool> {
    Ok(c.execute("DELETE FROM pairing_codes WHERE code = ?1 AND expires_at > ?2", params![code, now_ms()])? > 0)
}

// ---- games ----------------------------------------------------------------------------

struct GameRow {
    id: String,
    title: String,
    system: String,
    steam_appid: Option<u32>,
    head: Option<String>,
    created_at: i64,
    updated_at: i64,
    cover: Option<i64>,
    retention: Option<String>,
    count: u32,
    head_size: Option<u64>,
    head_files: Option<u32>,
    last_device: Option<String>,
}

const GAME_SELECT: &str = "SELECT g.id, g.title, g.system, g.steam_appid, g.head, g.created_at, g.updated_at, g.cover_version, g.retention,
    (SELECT COUNT(*) FROM snapshots s WHERE s.game_id = g.id), h.total_size, h.file_count, h.device_name
    FROM games g LEFT JOIN snapshots h ON h.id = g.head";

fn game_row(r: &Row) -> rusqlite::Result<GameRow> {
    Ok(GameRow {
        id: r.get(0)?,
        title: r.get(1)?,
        system: r.get(2)?,
        steam_appid: r.get(3)?,
        head: r.get(4)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
        cover: r.get(7)?,
        retention: r.get(8)?,
        count: r.get(9)?,
        head_size: r.get(10)?,
        head_files: r.get(11)?,
        last_device: r.get(12)?,
    })
}

fn assemble(rows: Vec<GameRow>, keys: &mut HashMap<String, Vec<String>>, sources: &mut HashMap<String, Vec<SourceInfo>>) -> Vec<Game> {
    rows.into_iter()
        .map(|g| Game {
            keys: keys.remove(&g.id).unwrap_or_default(),
            sources: sources.remove(&g.id).unwrap_or_default(),
            retention: g.retention.and_then(|r| serde_json::from_str(&r).ok()),
            id: g.id,
            title: g.title,
            system: g.system,
            steam_appid: g.steam_appid,
            head: g.head,
            head_size: g.head_size.unwrap_or(0),
            head_files: g.head_files.unwrap_or(0),
            created_at: g.created_at,
            updated_at: g.updated_at,
            snapshot_count: g.count,
            cover: g.cover,
            last_device: g.last_device,
        })
        .collect()
}

fn keys_map(c: &Connection, game: Option<&str>) -> Result<HashMap<String, Vec<String>>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let mut st = c.prepare("SELECT game_id, key FROM game_keys WHERE ?1 IS NULL OR game_id = ?1 ORDER BY key")?;
    for row in st.query_map([game], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (g, k) = row?;
        map.entry(g).or_default().push(k);
    }
    Ok(map)
}

fn sources_map(c: &Connection, game: Option<&str>) -> Result<HashMap<String, Vec<SourceInfo>>> {
    let mut map: HashMap<String, Vec<SourceInfo>> = HashMap::new();
    let mut st = c.prepare(
        "SELECT s.game_id, s.device_id, d.name, d.platform, s.local_id, s.kind, s.label, s.root, s.mode, s.last_seen
         FROM sources s JOIN devices d ON d.id = s.device_id WHERE ?1 IS NULL OR s.game_id = ?1 ORDER BY s.last_seen DESC",
    )?;
    let rows = st.query_map([game], |r| {
        let mode: String = r.get(8)?;
        Ok((
            r.get::<_, String>(0)?,
            SourceInfo {
                device_id: r.get(1)?,
                device_name: r.get(2)?,
                platform: r.get(3)?,
                local_id: r.get(4)?,
                kind: r.get(5)?,
                label: r.get(6)?,
                root: r.get(7)?,
                mode: serde_json::from_value(serde_json::Value::String(mode)).unwrap_or_default(),
                last_seen: r.get(9)?,
            },
        ))
    })?;
    for row in rows {
        let (g, s) = row?;
        map.entry(g).or_default().push(s);
    }
    Ok(map)
}

pub fn games(c: &Connection) -> Result<Vec<Game>> {
    let mut st = c.prepare(&format!("{GAME_SELECT} ORDER BY g.updated_at DESC"))?;
    let rows = st.query_map([], game_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(assemble(rows, &mut keys_map(c, None)?, &mut sources_map(c, None)?))
}

pub fn game(c: &Connection, id: &str) -> Result<Option<Game>> {
    let row = c.query_row(&format!("{GAME_SELECT} WHERE g.id = ?1"), [id], game_row).optional()?;
    Ok(row.map(|r| assemble(vec![r], &mut keys_map(c, Some(id)).unwrap_or_default(), &mut sources_map(c, Some(id)).unwrap_or_default()).remove(0)))
}

pub fn game_by_keys(c: &Connection, keys: &[String]) -> Result<Option<String>> {
    let mut best: Option<(String, i64)> = None;
    for k in keys {
        let found: Option<(String, i64)> = c
            .query_row(
                "SELECT g.id, g.updated_at FROM game_keys k JOIN games g ON g.id = k.game_id WHERE k.key = ?1",
                [k],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some(f) = found {
            if best.as_ref().map_or(true, |b| f.1 > b.1) {
                best = Some(f);
            }
        }
    }
    Ok(best.map(|b| b.0))
}

pub fn game_create(c: &Connection, ident: &GameIdentity) -> Result<String> {
    let id = new_id();
    let now = now_ms();
    c.execute(
        "INSERT INTO games(id, title, system, steam_appid, title_guess, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![id, ident.title, ident.system, ident.steam_appid, ident.title_is_guess, now],
    )?;
    Ok(id)
}

pub fn game_add_keys(c: &Connection, game: &str, keys: &[String]) -> Result<()> {
    for k in keys {
        c.execute("INSERT OR IGNORE INTO game_keys(key, game_id) VALUES (?1, ?2)", params![k, game])?;
    }
    Ok(())
}

pub fn game_title_guess(c: &Connection, game: &str) -> Result<bool> {
    Ok(c.query_row("SELECT title_guess FROM games WHERE id = ?1", [game], |r| r.get(0))?)
}

pub fn game_set_title(c: &Connection, game: &str, title: &str, guess: bool) -> Result<()> {
    c.execute("UPDATE games SET title = ?2, title_guess = ?3 WHERE id = ?1", params![game, title, guess])?;
    Ok(())
}

pub fn game_set_steam(c: &Connection, game: &str, appid: u32) -> Result<()> {
    c.execute("UPDATE games SET steam_appid = ?2 WHERE id = ?1 AND steam_appid IS NULL", params![game, appid])?;
    Ok(())
}

pub fn game_set_retention(c: &Connection, game: &str, r: Option<Retention>) -> Result<()> {
    let v = r.map(|r| serde_json::to_string(&r).unwrap());
    c.execute("UPDATE games SET retention = ?2 WHERE id = ?1", params![game, v])?;
    Ok(())
}

pub fn game_set_cover(c: &Connection, game: &str, version: Option<i64>) -> Result<()> {
    c.execute("UPDATE games SET cover_version = ?2, cover_tried_at = ?3 WHERE id = ?1", params![game, version, now_ms()])?;
    Ok(())
}

pub fn game_cover_tried(c: &Connection, game: &str) -> Result<()> {
    c.execute("UPDATE games SET cover_tried_at = ?2 WHERE id = ?1", params![game, now_ms()])?;
    Ok(())
}

/// Games that need a cover or a better title: (id, title, system, keys, steam_appid, title_guess).
pub fn games_needing_meta(c: &Connection, retry_after_ms: i64) -> Result<Vec<String>> {
    let mut st = c.prepare(
        "SELECT id FROM games WHERE (cover_version IS NULL OR title_guess = 1) AND (cover_tried_at IS NULL OR cover_tried_at < ?1)",
    )?;
    let rows = st.query_map([now_ms() - retry_after_ms], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}

pub fn game_mirror_dir(c: &Connection, game: &str) -> Result<Option<String>> {
    Ok(c.query_row("SELECT mirror_dir FROM games WHERE id = ?1", [game], |r| r.get(0)).optional()?.flatten())
}

pub fn game_set_mirror_dir(c: &Connection, game: &str, dir: Option<&str>) -> Result<()> {
    c.execute("UPDATE games SET mirror_dir = ?2 WHERE id = ?1", params![game, dir])?;
    Ok(())
}

pub fn mirror_dirs(c: &Connection) -> Result<Vec<(String, String)>> {
    let mut st = c.prepare("SELECT id, mirror_dir FROM games WHERE mirror_dir IS NOT NULL")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn game_delete(c: &Connection, game: &str) -> Result<bool> {
    Ok(c.execute("DELETE FROM games WHERE id = ?1", [game])? > 0)
}

pub fn source_upsert(c: &Connection, game: &str, device: &str, s: &SourceReport) -> Result<()> {
    let mode = serde_json::to_value(s.mode)?.as_str().unwrap_or("sync").to_string();
    c.execute(
        "INSERT INTO sources(game_id, device_id, local_id, kind, label, root, mode, last_seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(game_id, device_id, local_id) DO UPDATE SET kind = excluded.kind, label = excluded.label,
         root = excluded.root, mode = excluded.mode, last_seen = excluded.last_seen",
        params![game, device, s.local_id, s.kind, s.label, s.root, mode, now_ms()],
    )?;
    Ok(())
}

/// Moves everything of `from` into `into`.
pub fn game_merge(c: &mut Connection, into: &str, from: &str) -> Result<()> {
    let tx = c.transaction()?;
    tx.execute("UPDATE game_keys SET game_id = ?1 WHERE game_id = ?2", params![into, from])?;
    tx.execute("UPDATE snapshots SET game_id = ?1 WHERE game_id = ?2", params![into, from])?;
    tx.execute("UPDATE OR REPLACE sources SET game_id = ?1 WHERE game_id = ?2", params![into, from])?;
    tx.execute("DELETE FROM games WHERE id = ?1", [from])?;
    tx.commit()?;
    Ok(())
}

pub fn game_set_head(c: &Connection, game: &str, head: &str) -> Result<()> {
    c.execute("UPDATE games SET head = ?2, updated_at = ?3 WHERE id = ?1", params![game, head, now_ms()])?;
    Ok(())
}

pub fn game_head(c: &Connection, game: &str) -> Result<Option<Option<String>>> {
    Ok(c.query_row("SELECT head FROM games WHERE id = ?1", [game], |r| r.get(0)).optional()?)
}

// ---- snapshots ------------------------------------------------------------------------

const SNAP_COLS: &str =
    "s.id, s.game_id, s.parent, s.created_at, s.device_id, s.device_name, s.source_kind, s.source_label, s.kind, s.label, s.pinned, s.file_count, s.total_size, s.digest, (g.head = s.id)";

fn snap_row(r: &Row) -> rusqlite::Result<Snapshot> {
    let kind: String = r.get(8)?;
    Ok(Snapshot {
        id: r.get(0)?,
        game_id: r.get(1)?,
        parent: r.get(2)?,
        created_at: r.get(3)?,
        device_id: r.get(4)?,
        device_name: r.get(5)?,
        source_kind: r.get(6)?,
        source_label: r.get(7)?,
        kind: SnapshotKind::parse(&kind),
        label: r.get(9)?,
        pinned: r.get(10)?,
        file_count: r.get(11)?,
        total_size: r.get(12)?,
        digest: r.get(13)?,
        is_head: r.get::<_, Option<bool>>(14)?.unwrap_or(false),
    })
}

pub fn snapshots(c: &Connection, game: &str) -> Result<Vec<Snapshot>> {
    let mut st = c.prepare(&format!(
        "SELECT {SNAP_COLS} FROM snapshots s JOIN games g ON g.id = s.game_id WHERE s.game_id = ?1 ORDER BY s.created_at DESC, s.id DESC"
    ))?;
    let rows = st.query_map([game], snap_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn snapshot(c: &Connection, game: &str, id: &str) -> Result<Option<SnapshotDetail>> {
    let row = c
        .query_row(
            &format!("SELECT {SNAP_COLS}, s.files FROM snapshots s JOIN games g ON g.id = s.game_id WHERE s.id = ?1 AND s.game_id = ?2"),
            params![id, game],
            |r| Ok((snap_row(r)?, r.get::<_, String>(15)?)),
        )
        .optional()?;
    Ok(match row {
        Some((snapshot, files)) => Some(SnapshotDetail { snapshot, files: serde_json::from_str(&files)? }),
        None => None,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn snapshot_insert(
    c: &Connection,
    game: &str,
    parent: Option<&str>,
    device: Option<(&str, &str)>,
    source: Option<(&str, &str)>,
    kind: SnapshotKind,
    label: Option<&str>,
    files: &[FileEntry],
) -> Result<String> {
    let id = new_id();
    let digest = manifest_digest(files);
    let total: u64 = files.iter().map(|f| f.size).sum();
    c.execute(
        "INSERT INTO snapshots(id, game_id, parent, created_at, device_id, device_name, source_kind, source_label, kind, label, pinned, file_count, total_size, digest, files)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, ?11, ?12, ?13, ?14)",
        params![
            id,
            game,
            parent,
            now_ms(),
            device.map(|d| d.0),
            device.map(|d| d.1),
            source.map(|s| s.0),
            source.map(|s| s.1),
            kind.as_str(),
            label,
            files.len() as u32,
            total,
            digest,
            serde_json::to_string(files)?,
        ],
    )?;
    Ok(id)
}

pub fn snapshot_update(c: &Connection, game: &str, id: &str, upd: &UpdateSnapshot) -> Result<bool> {
    let mut n = 0;
    if let Some(p) = upd.pinned {
        n += c.execute("UPDATE snapshots SET pinned = ?3 WHERE id = ?1 AND game_id = ?2", params![id, game, p])?;
    }
    if let Some(label) = &upd.label {
        n += c.execute("UPDATE snapshots SET label = ?3 WHERE id = ?1 AND game_id = ?2", params![id, game, label])?;
    }
    Ok(n > 0)
}

pub fn snapshot_delete(c: &Connection, game: &str, id: &str) -> Result<bool> {
    Ok(c.execute("DELETE FROM snapshots WHERE id = ?1 AND game_id = ?2", params![id, game])? > 0)
}

/// Every blob hash referenced by any snapshot.
pub fn referenced_hashes(c: &Connection) -> Result<std::collections::HashSet<String>> {
    let mut set = std::collections::HashSet::new();
    let mut st = c.prepare("SELECT files FROM snapshots")?;
    for row in st.query_map([], |r| r.get::<_, String>(0))? {
        let files: Vec<FileEntry> = serde_json::from_str(&row?)?;
        set.extend(files.into_iter().map(|f| f.hash));
    }
    Ok(set)
}

// ---- blobs ------------------------------------------------------------------------------

pub fn blobs_missing(c: &Connection, hashes: &[String]) -> Result<Vec<String>> {
    let mut st = c.prepare("SELECT 1 FROM blobs WHERE hash = ?1")?;
    let mut missing = Vec::new();
    for h in hashes {
        if !st.exists([h])? {
            missing.push(h.clone());
        }
    }
    Ok(missing)
}

pub fn blob_insert(c: &Connection, hash: &str, size: u64, stored: u64) -> Result<()> {
    c.execute("INSERT OR IGNORE INTO blobs VALUES (?1, ?2, ?3, ?4)", params![hash, size, stored, now_ms()])?;
    Ok(())
}

pub fn blobs_older_than(c: &Connection, before: i64) -> Result<Vec<String>> {
    let mut st = c.prepare("SELECT hash FROM blobs WHERE created_at < ?1")?;
    let rows = st.query_map([before], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}

pub fn blob_delete(c: &Connection, hash: &str) -> Result<()> {
    c.execute("DELETE FROM blobs WHERE hash = ?1", [hash])?;
    Ok(())
}

pub fn stats(c: &Connection) -> Result<Stats> {
    let q = |sql: &str| -> Result<u64> { Ok(c.query_row(sql, [], |r| r.get::<_, Option<i64>>(0))?.unwrap_or(0) as u64) };
    Ok(Stats {
        games: q("SELECT COUNT(*) FROM games")? as u32,
        snapshots: q("SELECT COUNT(*) FROM snapshots")? as u32,
        devices: q("SELECT COUNT(*) FROM devices")? as u32,
        blobs: q("SELECT COUNT(*) FROM blobs")? as u32,
        stored_bytes: q("SELECT SUM(stored_size) FROM blobs")?,
        current_bytes: q("SELECT SUM(s.total_size) FROM games g JOIN snapshots s ON s.id = g.head")?,
        data_dir: String::new(),
        ludusavi_games: 0,
    })
}

// ---- steam cloud ---------------------------------------------------------------------

/// A file Steam Cloud listed at the last check.
#[derive(Debug, Clone, PartialEq)]
pub struct SteamSeen {
    pub time: i64,
    /// The size as the Steam page shows it ("6.69 MB"), to notice changes.
    pub listed_size: u64,
    pub hash: String,
    pub size: u64,
}

/// What Steam Cloud listed for an app at the last check, by canonical path.
pub fn steam_seen(c: &Connection, appid: u32) -> Result<HashMap<String, SteamSeen>> {
    let mut st = c.prepare("SELECT path, time, listed_size, hash, size FROM steam_cloud_files WHERE appid = ?1")?;
    let rows = st
        .query_map([appid], |r| {
            Ok((r.get::<_, String>(0)?, SteamSeen { time: r.get(1)?, listed_size: r.get(2)?, hash: r.get(3)?, size: r.get(4)? }))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(rows)
}

pub fn steam_seen_set(c: &mut Connection, appid: u32, files: &[(String, SteamSeen)]) -> Result<()> {
    let tx = c.transaction()?;
    tx.execute("DELETE FROM steam_cloud_files WHERE appid = ?1", [appid])?;
    for (path, f) in files {
        tx.execute(
            "INSERT INTO steam_cloud_files VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![appid, path, f.time, f.listed_size, f.hash, f.size],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn steam_seen_clear(c: &Connection) -> Result<()> {
    c.execute("DELETE FROM steam_cloud_files", [])?;
    Ok(())
}

// ---- activity ---------------------------------------------------------------------------

pub fn log(c: &Connection, kind: &str, game: Option<&str>, device: Option<&str>, message: &str) -> Result<()> {
    c.execute(
        "INSERT INTO activity(at, kind, game_id, device_name, message) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![now_ms(), kind, game, device, message],
    )?;
    // Keep the log bounded.
    c.execute("DELETE FROM activity WHERE id < (SELECT MAX(id) - 5000 FROM activity)", [])?;
    Ok(())
}

pub fn activity(c: &Connection, limit: u32, game: Option<&str>) -> Result<Vec<Activity>> {
    let mut st = c.prepare(
        "SELECT a.id, a.at, a.kind, a.game_id, g.title, a.device_name, a.message FROM activity a LEFT JOIN games g ON g.id = a.game_id
         WHERE ?2 IS NULL OR a.game_id = ?2 ORDER BY a.at DESC, a.id DESC LIMIT ?1",
    )?;
    let rows = st
        .query_map(params![limit, game], |r| {
            Ok(Activity {
                id: r.get(0)?,
                at: r.get(1)?,
                kind: r.get(2)?,
                game_id: r.get(3)?,
                game_title: r.get(4)?,
                device_name: r.get(5)?,
                message: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
