//! Small control API on 127.0.0.1 for the Steam Deck plugin.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use savesync_core::model::SyncMode;
use savesync_core::runner::RunnerHandle;
use savesync_core::sync::{Engine, SyncFilter};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
struct Ctx {
    engine: Arc<Engine>,
    runner: RunnerHandle,
}

type ApiResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

fn fail(e: impl std::fmt::Display) -> (StatusCode, Json<Value>) {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() })))
}

pub async fn serve(engine: Arc<Engine>, runner: RunnerHandle, port: u16) -> anyhow::Result<()> {
    let app = Router::new()
        .route("/status", get(status))
        .route("/sync", post(sync))
        .route("/pair", post(pair))
        .route("/unpair", post(unpair))
        .route("/config", get(get_config).patch(patch_config))
        .route("/source-mode", post(source_mode))
        .with_state(Ctx { engine, runner });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    tracing::info!("local control API on http://127.0.0.1:{port}");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn status(State(c): State<Ctx>) -> Json<Value> {
    Json(serde_json::to_value(c.engine.status()).unwrap_or_default())
}

#[derive(Deserialize, Default)]
struct SyncBody {
    #[serde(default)]
    game_id: Option<String>,
    #[serde(default)]
    source_id: Option<String>,
}

async fn sync(State(c): State<Ctx>, body: Option<Json<SyncBody>>) -> ApiResult {
    let b = body.map(|b| b.0).unwrap_or_default();
    let filter = match (b.game_id, b.source_id) {
        (Some(g), _) => SyncFilter::Game(g),
        (_, Some(s)) => SyncFilter::Source(s),
        _ => SyncFilter::All,
    };
    let report = c.runner.sync(filter).await.map_err(fail)?;
    Ok(Json(json!({ "report": report, "status": c.engine.status() })))
}

#[derive(Deserialize)]
struct PairBody {
    server: String,
    secret: String,
    #[serde(default)]
    name: Option<String>,
}

async fn pair(State(c): State<Ctx>, Json(b): Json<PairBody>) -> ApiResult {
    let resp = c.engine.pair(&b.server, &b.secret, b.name).await.map_err(fail)?;
    c.runner.kick(SyncFilter::All);
    Ok(Json(json!({ "server_name": resp.server_name })))
}

async fn unpair(State(c): State<Ctx>) -> ApiResult {
    c.engine.unpair().map_err(fail)?;
    Ok(Json(json!({ "ok": true })))
}

async fn get_config(State(c): State<Ctx>) -> Json<Value> {
    let cfg = c.engine.config();
    Json(json!({
        "server_url": cfg.server_url,
        "device_name": cfg.device_name,
        "interval_minutes": cfg.interval_minutes,
        "watch": cfg.watch,
        "paused": cfg.paused,
    }))
}

#[derive(Deserialize)]
struct ConfigPatch {
    device_name: Option<String>,
    interval_minutes: Option<u32>,
    watch: Option<bool>,
    paused: Option<bool>,
}

async fn patch_config(State(c): State<Ctx>, Json(p): Json<ConfigPatch>) -> ApiResult {
    c.engine
        .update_config(|cfg| {
            if let Some(n) = p.device_name.filter(|n| !n.trim().is_empty()) {
                cfg.device_name = n;
            }
            if let Some(i) = p.interval_minutes {
                cfg.interval_minutes = i.clamp(1, 24 * 60);
            }
            if let Some(w) = p.watch {
                cfg.watch = w;
            }
            if let Some(paused) = p.paused {
                cfg.paused = paused;
            }
        })
        .map_err(fail)?;
    c.runner.config_changed();
    Ok(get_config(State(c)).await)
}

#[derive(Deserialize)]
struct ModeBody {
    id: String,
    mode: Option<SyncMode>,
}

async fn source_mode(State(c): State<Ctx>, Json(b): Json<ModeBody>) -> ApiResult {
    c.engine.set_source_mode(&b.id, b.mode).map_err(fail)?;
    Ok(Json(json!({ "ok": true })))
}
