//! HTTP API under `/api`. See `savesync_core::model` for the types.

use crate::auth::{self, Admin, Auth, Principal};
use crate::error::{not_found, AppError, AppResult};
use crate::state::Shared;
use crate::{db, maintenance, meta, steam};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use savesync_core::model::*;
use savesync_core::now_ms;
use serde::Deserialize;
use std::io::Write;

pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/info", get(info))
        .route("/setup", post(setup))
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .route("/password", post(change_password))
        .route("/pairing-codes", post(new_pairing_code))
        .route("/pair", post(pair))
        .route("/devices", get(list_devices))
        .route("/devices/{id}", axum::routing::patch(rename_device).delete(delete_device))
        .route("/games", get(list_games))
        .route("/games/resolve", post(resolve_game))
        .route("/games/{id}", get(get_game).patch(update_game).delete(delete_game))
        .route("/games/{id}/merge", post(merge_game))
        .route("/games/{id}/cover", get(get_cover).put(put_cover).layer(DefaultBodyLimit::max(16 * 1024 * 1024)))
        .route("/games/{id}/cover/refresh", post(refresh_cover))
        .route("/games/{id}/snapshots", get(list_snapshots).post(create_snapshot))
        .route("/games/{id}/snapshots/{sid}", get(get_snapshot).patch(update_snapshot).delete(delete_snapshot))
        .route("/games/{id}/snapshots/{sid}/restore", post(restore_snapshot))
        .route("/games/{id}/snapshots/{sid}/download", get(download_snapshot))
        .route("/blobs/check", post(check_blobs))
        .route("/blobs/{hash}", put(put_blob).get(get_blob).layer(DefaultBodyLimit::disable()))
        .route("/activity", get(list_activity).post(report_activity))
        .route("/settings", get(get_settings).put(put_settings))
        .route("/stats", get(stats))
        .route("/meta/ludusavi", get(ludusavi))
        .route("/maintenance/prune", post(prune_now))
        .route("/steam", get(steam_status).delete(steam_disconnect))
        .route("/steam/connect", post(steam_connect).delete(steam_cancel))
        .route("/steam/check", post(steam_check))
        .merge(crate::oidc::routes())
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .with_state(state)
}

fn bad(msg: impl Into<String>) -> AppError {
    AppError::BadRequest(msg.into())
}

// ---- auth ---------------------------------------------------------------------------

async fn info(State(s): State<Shared>) -> Json<ServerInfo> {
    Json(ServerInfo {
        app: Some("savesync".into()),
        name: s.settings().server_name,
        version: env!("CARGO_PKG_VERSION").into(),
        api: API_VERSION,
        needs_setup: auth::needs_setup(&s),
    })
}

#[derive(Deserialize)]
struct PasswordBody {
    password: String,
    #[serde(default)]
    server_name: Option<String>,
}

/// Signs the browser in: a new session and its cookie.
pub fn session_cookie_header(s: &Shared, headers: &HeaderMap) -> AppResult<HeaderValue> {
    let token = auth::random_token(32);
    db::session_create(&s.db(), &auth::token_hash(&token), auth::SESSION_TTL_MS)?;
    let secure = crate::public::is_https(&s.cfg, headers);
    Ok(HeaderValue::from_str(&auth::session_cookie(&token, secure)).unwrap())
}

fn login_response(s: &Shared, headers: &HeaderMap) -> AppResult<Response> {
    let cookie = session_cookie_header(s, headers)?;
    let mut resp = Json(serde_json::json!({ "ok": true })).into_response();
    resp.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(resp)
}

async fn setup(State(s): State<Shared>, headers: HeaderMap, Json(b): Json<PasswordBody>) -> AppResult<Response> {
    if !auth::needs_setup(&s) {
        return Err(AppError::Forbidden("already set up".into()));
    }
    if b.password.chars().count() < 6 {
        return Err(bad("choose a password with at least 6 characters"));
    }
    let hash = auth::hash_password(&b.password)?;
    {
        let conn = s.db();
        db::meta_set(&conn, "admin_password", &hash)?;
        if let Some(name) = b.server_name.filter(|n| !n.trim().is_empty()) {
            let mut settings = db::settings(&conn, &s.cfg.defaults)?;
            settings.server_name = name.trim().to_string();
            db::meta_set(&conn, "settings", &serde_json::to_string(&settings).unwrap())?;
        }
    }
    login_response(&s, &headers)
}

async fn login(State(s): State<Shared>, headers: HeaderMap, Json(b): Json<PasswordBody>) -> AppResult<Response> {
    if !crate::oidc::password_allowed(&s) {
        let name = crate::oidc::config(&s).map(|c| c.name).unwrap_or_default();
        return Err(AppError::Forbidden(format!("the password is turned off, sign in with {name}")));
    }
    if !auth::verify_password(&s, &b.password) {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        return Err(AppError::Forbidden("wrong password".into()));
    }
    login_response(&s, &headers)
}

async fn logout(State(s): State<Shared>, req: axum::extract::Request) -> AppResult<Response> {
    let (parts, _) = req.into_parts();
    if let Some(t) = auth::session_token(&parts) {
        db::session_delete(&s.db(), &auth::token_hash(&t))?;
    }
    let mut resp = Json(serde_json::json!({ "ok": true })).into_response();
    resp.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&auth::clear_cookie()).unwrap());
    Ok(resp)
}

async fn me(Auth(p): Auth) -> Json<serde_json::Value> {
    Json(match p {
        Principal::Admin => serde_json::json!({ "role": "admin" }),
        Principal::Device { id, name } => serde_json::json!({ "role": "device", "device_id": id, "name": name }),
    })
}

#[derive(Deserialize)]
struct ChangePassword {
    current: String,
    new: String,
}

async fn change_password(State(s): State<Shared>, _: Admin, Json(b): Json<ChangePassword>) -> AppResult<Json<serde_json::Value>> {
    if !auth::verify_password(&s, &b.current) {
        return Err(AppError::Forbidden("current password is wrong".into()));
    }
    if b.new.chars().count() < 6 {
        return Err(bad("choose a password with at least 6 characters"));
    }
    db::meta_set(&s.db(), "admin_password", &auth::hash_password(&b.new)?)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn new_pairing_code(State(s): State<Shared>, _: Admin) -> AppResult<Json<PairingCode>> {
    let code = auth::pairing_code();
    let expires_at = now_ms() + 15 * 60 * 1000;
    db::pairing_code_create(&s.db(), &code, expires_at)?;
    Ok(Json(PairingCode { code, expires_at }))
}

async fn pair(State(s): State<Shared>, Json(req): Json<PairRequest>) -> AppResult<Json<PairResponse>> {
    let ok = match (&req.code, &req.password) {
        (Some(code), _) => {
            let code: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
            db::pairing_code_consume(&s.db(), &code)?
        }
        (None, Some(pw)) => crate::oidc::password_allowed(&s) && auth::verify_password(&s, pw),
        _ => false,
    };
    if !ok {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        return Err(AppError::Forbidden("wrong or expired pairing code / password".into()));
    }
    let name = if req.name.trim().is_empty() { "Device".to_string() } else { req.name.trim().chars().take(60).collect() };
    let token = auth::random_token(32);
    let conn = s.db();
    let device_id = db::device_create(&conn, &name, &req.platform, req.version.as_deref(), &auth::token_hash(&token))?;
    db::log(&conn, "pair", None, Some(&name), &format!("{name} was added ({})", req.platform))?;
    drop(conn);
    Ok(Json(PairResponse { device_id, token, server_name: s.settings().server_name }))
}

async fn list_devices(State(s): State<Shared>, _: Auth) -> AppResult<Json<Vec<Device>>> {
    Ok(Json(db::devices(&s.db())?))
}

#[derive(Deserialize)]
struct RenameDevice {
    name: String,
}

async fn rename_device(State(s): State<Shared>, _: Admin, Path(id): Path<String>, Json(b): Json<RenameDevice>) -> AppResult<StatusCode> {
    if b.name.trim().is_empty() {
        return Err(bad("name must not be empty"));
    }
    if !db::device_rename(&s.db(), &id, b.name.trim())? {
        return Err(not_found("device"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_device(State(s): State<Shared>, _: Admin, Path(id): Path<String>) -> AppResult<StatusCode> {
    if !db::device_delete(&s.db(), &id)? {
        return Err(not_found("device"));
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---- games ----------------------------------------------------------------------------

async fn list_games(State(s): State<Shared>, _: Auth) -> AppResult<Json<Vec<Game>>> {
    Ok(Json(db::games(&s.db())?))
}

fn load_game(s: &Shared, id: &str) -> AppResult<Game> {
    db::game(&s.db(), id)?.ok_or_else(|| not_found("game"))
}

async fn get_game(State(s): State<Shared>, _: Auth, Path(id): Path<String>) -> AppResult<Json<Game>> {
    Ok(Json(load_game(&s, &id)?))
}

async fn resolve_game(State(s): State<Shared>, Auth(p): Auth, Json(req): Json<ResolveRequest>) -> AppResult<Json<Game>> {
    let Some(device) = p.device_id().map(String::from) else {
        return Err(AppError::Forbidden("only devices register save locations".into()));
    };
    if req.identity.keys.is_empty() {
        return Err(bad("identity needs at least one key"));
    }
    let (id, created) = {
        let conn = s.db();
        let (id, created) = match db::game_by_keys(&conn, &req.identity.keys)? {
            Some(id) => (id, false),
            None => (db::game_create(&conn, &req.identity)?, true),
        };
        db::game_add_keys(&conn, &id, &req.identity.keys)?;
        if let Some(appid) = req.identity.steam_appid {
            db::game_set_steam(&conn, &id, appid)?;
        }
        if !created && !req.identity.title_is_guess && db::game_title_guess(&conn, &id)? {
            db::game_set_title(&conn, &id, &req.identity.title, false)?;
        }
        db::source_upsert(&conn, &id, &device, &req.source)?;
        if created {
            db::log(&conn, "new", Some(&id), Some(&p.device_name()), &format!("Found {} ({})", req.identity.title, req.source.label))?;
        }
        (id, created)
    };
    if created {
        let _ = s.meta_tx.send(id.clone());
    }
    Ok(Json(load_game(&s, &id)?))
}

async fn update_game(State(s): State<Shared>, _: Auth, Path(id): Path<String>, Json(u): Json<UpdateGame>) -> AppResult<Json<Game>> {
    load_game(&s, &id)?;
    {
        let conn = s.db();
        if let Some(t) = u.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            db::game_set_title(&conn, &id, t, false)?;
        }
        if let Some(r) = u.retention {
            db::game_set_retention(&conn, &id, r)?;
        }
        let keys: Vec<String> = u.add_keys.iter().map(|k| k.trim().to_string()).filter(|k| k.contains(':')).collect();
        db::game_add_keys(&conn, &id, &keys)?;
    }
    if let Some(url) = u.cover_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        let bytes = meta::download_image(&s, url).await.map_err(|e| bad(format!("could not load the image: {e}")))?;
        meta::save_cover(&s, &id, &bytes)?;
    }
    let _ = s.changed_tx.send(id.clone());
    Ok(Json(load_game(&s, &id)?))
}

async fn delete_game(State(s): State<Shared>, _: Admin, Path(id): Path<String>) -> AppResult<StatusCode> {
    let game = load_game(&s, &id)?;
    {
        let conn = s.db();
        db::game_delete(&conn, &id)?;
        db::log(&conn, "delete", None, Some("Web console"), &format!("Deleted {} and all its checkpoints", game.title))?;
    }
    let _ = std::fs::remove_file(meta::cover_path(&s, &id));
    let _ = s.changed_tx.send(id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct MergeBody {
    from: String,
}

/// Merges another game into this one (e.g. an emulator and a recomp of the same
/// game). The current saves of both are combined into a new checkpoint.
async fn merge_game(State(s): State<Shared>, Auth(p): Auth, Path(id): Path<String>, Json(b): Json<MergeBody>) -> AppResult<Json<Game>> {
    if b.from == id {
        return Err(bad("cannot merge a game with itself"));
    }
    let into = load_game(&s, &id)?;
    let from = load_game(&s, &b.from)?;
    {
        let mut conn = s.db();
        let head_files = |game: &Game, conn: &rusqlite::Connection| -> AppResult<Vec<FileEntry>> {
            Ok(match &game.head {
                Some(h) => db::snapshot(conn, &game.id, h)?.map(|d| d.files).unwrap_or_default(),
                None => Vec::new(),
            })
        };
        let mut files = head_files(&into, &conn)?;
        for f in head_files(&from, &conn)? {
            match files.iter_mut().find(|x| x.path == f.path) {
                Some(existing) if existing.mtime >= f.mtime => {}
                Some(existing) => *existing = f,
                None => files.push(f),
            }
        }
        db::game_merge(&mut conn, &id, &b.from)?;
        if from.head.is_some() {
            let label = format!("Merged with {}", from.title);
            let sid = db::snapshot_insert(&conn, &id, into.head.as_deref(), None, None, SnapshotKind::Manual, Some(&label), &files)?;
            db::game_set_head(&conn, &id, &sid)?;
        }
        db::log(&conn, "merge", Some(&id), Some(&p.device_name()), &format!("Merged {} into {}", from.title, into.title))?;
    }
    let _ = std::fs::remove_file(meta::cover_path(&s, &b.from));
    let _ = s.changed_tx.send(id.clone());
    let _ = s.changed_tx.send(b.from.clone());
    Ok(Json(load_game(&s, &id)?))
}

async fn get_cover(State(s): State<Shared>, Path(id): Path<String>) -> AppResult<Response> {
    let data = tokio::fs::read(meta::cover_path(&s, &id)).await.map_err(|_| not_found("cover"))?;
    let ct = meta::sniff_image(&data).unwrap_or("application/octet-stream");
    Ok((
        [(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "public, max-age=604800, immutable")],
        data,
    )
        .into_response())
}

async fn put_cover(State(s): State<Shared>, _: Auth, Path(id): Path<String>, body: Bytes) -> AppResult<Json<Game>> {
    load_game(&s, &id)?;
    meta::save_cover(&s, &id, &body).map_err(|e| bad(e.to_string()))?;
    Ok(Json(load_game(&s, &id)?))
}

async fn refresh_cover(State(s): State<Shared>, _: Auth, Path(id): Path<String>) -> AppResult<Json<Game>> {
    load_game(&s, &id)?;
    meta::enrich(&s, &id, true).await;
    Ok(Json(load_game(&s, &id)?))
}

// ---- snapshots -------------------------------------------------------------------------

async fn list_snapshots(State(s): State<Shared>, _: Auth, Path(id): Path<String>) -> AppResult<Json<Vec<Snapshot>>> {
    load_game(&s, &id)?;
    Ok(Json(db::snapshots(&s.db(), &id)?))
}

async fn get_snapshot(State(s): State<Shared>, _: Auth, Path((id, sid)): Path<(String, String)>) -> AppResult<Json<SnapshotDetail>> {
    Ok(Json(db::snapshot(&s.db(), &id, &sid)?.ok_or_else(|| not_found("checkpoint"))?))
}

fn valid_canonical(p: &str) -> bool {
    p.starts_with('<')
        && p.contains('>')
        && !p.contains('\\')
        && !p.contains('\0')
        && p.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
}

async fn create_snapshot(
    State(s): State<Shared>,
    Auth(p): Auth,
    Path(id): Path<String>,
    Json(req): Json<CreateSnapshotRequest>,
) -> AppResult<Json<Snapshot>> {
    if req.files.iter().any(|f| !valid_canonical(&f.path) || !is_valid_hash(&f.hash)) {
        return Err(bad("invalid file entry"));
    }
    let mut seen = std::collections::HashSet::new();
    if !req.files.iter().all(|f| seen.insert(f.path.as_str())) {
        return Err(bad("duplicate file path"));
    }
    let snapshot_id = {
        let conn = s.db();
        let head = db::game_head(&conn, &id)?.ok_or_else(|| not_found("game"))?;
        if req.make_head && req.parent != head {
            return Err(AppError::Conflict(head));
        }
        let hashes: Vec<String> = req.files.iter().map(|f| f.hash.clone()).collect();
        let missing = db::blobs_missing(&conn, &hashes)?;
        if !missing.is_empty() {
            return Err(bad(format!("{} file(s) were not uploaded", missing.len())));
        }
        // Identical to the current checkpoint: nothing to do.
        if req.make_head {
            if let Some(h) = &head {
                if let Some(cur) = db::snapshot(&conn, &id, h)? {
                    if cur.snapshot.digest == manifest_digest(&req.files) {
                        if let (Some(src), Some(dev)) = (&req.source, p.device_id()) {
                            db::source_upsert(&conn, &id, dev, src)?;
                        }
                        return Ok(Json(cur.snapshot));
                    }
                }
            }
        }
        let device_name = p.device_name();
        let sid = db::snapshot_insert(
            &conn,
            &id,
            req.parent.as_deref(),
            Some((p.device_id().unwrap_or("console"), &device_name)),
            req.source.as_ref().map(|s| (s.kind.as_str(), s.label.as_str())),
            req.kind,
            req.label.as_deref(),
            &req.files,
        )?;
        if req.make_head {
            db::game_set_head(&conn, &id, &sid)?;
        }
        if let (Some(src), Some(dev)) = (&req.source, p.device_id()) {
            db::source_upsert(&conn, &id, dev, src)?;
        }
        let what = req.source.as_ref().map(|s| s.label.clone()).unwrap_or_default();
        let msg = match req.kind {
            SnapshotKind::Conflict => format!("Kept a conflicting save from {device_name} ({what})"),
            _ => format!("New checkpoint from {device_name} ({what})"),
        };
        db::log(&conn, if req.kind == SnapshotKind::Conflict { "conflict" } else { "upload" }, Some(&id), Some(&device_name), &msg)?;
        sid
    };
    let _ = s.changed_tx.send(id.clone());
    let detail = db::snapshot(&s.db(), &id, &snapshot_id)?.ok_or_else(|| not_found("checkpoint"))?;
    Ok(Json(detail.snapshot))
}

async fn update_snapshot(
    State(s): State<Shared>,
    _: Auth,
    Path((id, sid)): Path<(String, String)>,
    Json(u): Json<UpdateSnapshot>,
) -> AppResult<Json<Snapshot>> {
    let conn = s.db();
    if !db::snapshot_update(&conn, &id, &sid, &u)? && db::snapshot(&conn, &id, &sid)?.is_none() {
        return Err(not_found("checkpoint"));
    }
    Ok(Json(db::snapshot(&conn, &id, &sid)?.ok_or_else(|| not_found("checkpoint"))?.snapshot))
}

async fn delete_snapshot(State(s): State<Shared>, _: Auth, Path((id, sid)): Path<(String, String)>) -> AppResult<StatusCode> {
    let conn = s.db();
    let snap = db::snapshot(&conn, &id, &sid)?.ok_or_else(|| not_found("checkpoint"))?;
    if snap.snapshot.is_head {
        return Err(bad("the current checkpoint cannot be deleted; restore another one first"));
    }
    db::snapshot_delete(&conn, &id, &sid)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Makes an older checkpoint current again. Devices download it on their next sync;
/// the checkpoint that was current before stays in the history.
async fn restore_snapshot(State(s): State<Shared>, Auth(p): Auth, Path((id, sid)): Path<(String, String)>) -> AppResult<Json<Snapshot>> {
    let new_id = {
        let conn = s.db();
        let target = db::snapshot(&conn, &id, &sid)?.ok_or_else(|| not_found("checkpoint"))?;
        let head = db::game_head(&conn, &id)?.flatten();
        let when = chrono::DateTime::from_timestamp_millis(target.snapshot.created_at)
            .map(|d| d.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string())
            .unwrap_or_default();
        let label = format!("Restored checkpoint from {when}");
        let name = p.device_name();
        let new_id = db::snapshot_insert(
            &conn,
            &id,
            head.as_deref(),
            Some((p.device_id().unwrap_or("console"), &name)),
            Some(("restore", "Restore")),
            SnapshotKind::Restore,
            Some(&label),
            &target.files,
        )?;
        db::game_set_head(&conn, &id, &new_id)?;
        db::log(&conn, "restore", Some(&id), Some(&name), &format!("{label}; devices will download it on their next sync"))?;
        new_id
    };
    let _ = s.changed_tx.send(id.clone());
    Ok(Json(db::snapshot(&s.db(), &id, &new_id)?.ok_or_else(|| not_found("checkpoint"))?.snapshot))
}

async fn download_snapshot(State(s): State<Shared>, _: Auth, Path((id, sid)): Path<(String, String)>) -> AppResult<Response> {
    let (game, detail) = {
        let conn = s.db();
        let game = db::game(&conn, &id)?.ok_or_else(|| not_found("game"))?;
        let detail = db::snapshot(&conn, &id, &sid)?.ok_or_else(|| not_found("checkpoint"))?;
        (game, detail)
    };
    let s2 = s.clone();
    let files = detail.files.clone();
    let zip_bytes = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for f in &files {
            let data = s2.blobs.get(&f.hash)?;
            // Keep each file's own modification time (ZIP stores local time, 1980 or later).
            let mut file_opts = opts;
            if let Some(t) = chrono::DateTime::from_timestamp_millis(f.mtime).filter(|_| f.mtime > 0) {
                use chrono::{Datelike, Timelike};
                let t = t.with_timezone(&chrono::Local);
                if let Ok(dt) = zip::DateTime::from_date_and_time(
                    t.year().clamp(1980, 2107) as u16,
                    t.month() as u8,
                    t.day() as u8,
                    t.hour() as u8,
                    t.minute() as u8,
                    t.second() as u8,
                ) {
                    file_opts = file_opts.last_modified_time(dt);
                }
            }
            w.start_file(maintenance::display_path(&f.path), file_opts)?;
            w.write_all(&data)?;
        }
        Ok(w.finish()?.into_inner())
    })
    .await??;
    let date = chrono::DateTime::from_timestamp_millis(detail.snapshot.created_at)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H-%M").to_string())
        .unwrap_or_default();
    let filename = format!("{} {}.zip", savesync_core::names::sanitize_dir_name(&game.title), date);
    let disposition = format!("attachment; filename=\"savesync.zip\"; filename*=UTF-8''{}", meta::percent_encode(&filename));
    Ok((
        [(header::CONTENT_TYPE, "application/zip".to_string()), (header::CONTENT_DISPOSITION, disposition)],
        zip_bytes,
    )
        .into_response())
}

// ---- blobs ------------------------------------------------------------------------------

async fn check_blobs(State(s): State<Shared>, _: Auth, Json(req): Json<CheckBlobsRequest>) -> AppResult<Json<CheckBlobsResponse>> {
    if req.hashes.iter().any(|h| !is_valid_hash(h)) {
        return Err(bad("invalid hash"));
    }
    Ok(Json(CheckBlobsResponse { missing: db::blobs_missing(&s.db(), &req.hashes)? }))
}

async fn put_blob(State(s): State<Shared>, _: Auth, Path(hash): Path<String>, body: Bytes) -> AppResult<StatusCode> {
    if !is_valid_hash(&hash) {
        return Err(bad("invalid hash"));
    }
    let s2 = s.clone();
    let h = hash.clone();
    let size = body.len() as u64;
    let stored = tokio::task::spawn_blocking(move || s2.blobs.put(&h, &body)).await?.map_err(|e| bad(e.to_string()))?;
    db::blob_insert(&s.db(), &hash, size, stored)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_blob(State(s): State<Shared>, _: Auth, Path(hash): Path<String>) -> AppResult<Response> {
    if !is_valid_hash(&hash) {
        return Err(bad("invalid hash"));
    }
    let s2 = s.clone();
    let data = tokio::task::spawn_blocking(move || s2.blobs.get(&hash)).await?.map_err(|_| not_found("file"))?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], Body::from(data)).into_response())
}

// ---- activity, settings, stats ------------------------------------------------------------

#[derive(Deserialize)]
struct ActivityQuery {
    limit: Option<u32>,
    game: Option<String>,
}

async fn list_activity(State(s): State<Shared>, _: Auth, Query(q): Query<ActivityQuery>) -> AppResult<Json<Vec<Activity>>> {
    Ok(Json(db::activity(&s.db(), q.limit.unwrap_or(100).min(1000), q.game.as_deref())?))
}

async fn report_activity(State(s): State<Shared>, Auth(p): Auth, Json(r): Json<ReportActivity>) -> AppResult<Json<serde_json::Value>> {
    let kind = match r.kind.as_str() {
        "download" | "conflict" | "error" => r.kind.as_str(),
        _ => "info",
    };
    db::log(&s.db(), kind, r.game_id.as_deref(), Some(&p.device_name()), &r.message.chars().take(500).collect::<String>())?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn get_settings(State(s): State<Shared>, _: Auth) -> Json<Settings> {
    Json(s.settings())
}

async fn put_settings(State(s): State<Shared>, _: Admin, Json(new): Json<Settings>) -> AppResult<Json<Settings>> {
    if new.retention.keep_last < 1 {
        return Err(bad("keep at least the last checkpoint"));
    }
    let mirror_changed = new.mirror != s.settings().mirror;
    db::meta_set(&s.db(), "settings", &serde_json::to_string(&new).map_err(anyhow::Error::from)?)?;
    let ids: Vec<String> = db::games(&s.db())?.into_iter().map(|g| g.id).collect();
    for id in ids {
        let _ = s.changed_tx.send(id);
    }
    if mirror_changed {
        tracing::info!("mirror {}", if new.mirror { "enabled" } else { "disabled" });
    }
    Ok(Json(new))
}

async fn stats(State(s): State<Shared>, _: Auth) -> AppResult<Json<Stats>> {
    let mut st = db::stats(&s.db())?;
    st.data_dir = s.cfg.data.display().to_string();
    st.ludusavi_games = s.ludusavi.read().unwrap().as_ref().map(|c| c.games).unwrap_or(0);
    Ok(Json(st))
}

async fn ludusavi(State(s): State<Shared>, _: Auth, headers: HeaderMap) -> AppResult<Response> {
    let cache = s.ludusavi.read().unwrap();
    let Some(c) = cache.as_ref() else {
        return Err(AppError::Unavailable("the game database is still downloading".into()));
    };
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(c.etag.as_str()) {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    Ok((
        [(header::CONTENT_TYPE, "application/zstd".to_string()), (header::ETAG, c.etag.clone())],
        Body::from(c.bytes.as_ref().clone()),
    )
        .into_response())
}

async fn prune_now(State(s): State<Shared>, _: Admin) -> AppResult<Json<serde_json::Value>> {
    let s2 = s.clone();
    let removed = tokio::task::spawn_blocking(move || -> anyhow::Result<usize> {
        maintenance::prune_all(&s2)?;
        maintenance::gc(&s2)
    })
    .await??;
    Ok(Json(serde_json::json!({ "removed_blobs": removed })))
}

// ---- steam cloud ----------------------------------------------------------------------------

async fn steam_status(State(s): State<Shared>, _: Admin) -> Json<SteamStatus> {
    Json(steam::status(&s))
}

async fn steam_connect(State(s): State<Shared>, _: Admin) -> AppResult<Json<SteamStatus>> {
    steam::connect(&s).await.map_err(|e| bad(e.to_string()))?;
    Ok(Json(steam::status(&s)))
}

async fn steam_cancel(State(s): State<Shared>, _: Admin) -> Json<SteamStatus> {
    steam::cancel(&s);
    Json(steam::status(&s))
}

async fn steam_check(State(s): State<Shared>, _: Admin) -> Json<SteamStatus> {
    steam::check_now(&s);
    Json(steam::status(&s))
}

async fn steam_disconnect(State(s): State<Shared>, _: Admin) -> AppResult<Json<SteamStatus>> {
    steam::disconnect(&s).await?;
    Ok(Json(steam::status(&s)))
}
