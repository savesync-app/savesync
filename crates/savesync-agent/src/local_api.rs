//! Small control API on 127.0.0.1 for the Steam Deck plugin.
//!
//! Only for programs on this device. A website in a browser can reach 127.0.0.1 too, so requests
//! from a browser are refused, and so is any other host name (DNS rebinding points a website's
//! own name at 127.0.0.1).

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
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
        .layer(axum::middleware::from_fn(only_this_device))
        .with_state(Ctx { engine, runner });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    tracing::info!("local control API on http://127.0.0.1:{port}");
    axum::serve(listener, app).await?;
    Ok(())
}

/// True for a program on this device: the host is 127.0.0.1 or localhost, and nothing says it
/// came from a web page (browsers send `Origin` and `Sec-Fetch-Site`, the plugin's Python does not).
fn from_this_device(h: &HeaderMap) -> bool {
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let name = host.rsplit_once(':').map_or(host, |(n, _)| n);
    matches!(name, "127.0.0.1" | "localhost") && !h.contains_key(header::ORIGIN) && !h.contains_key("sec-fetch-site")
}

async fn only_this_device(req: Request, next: Next) -> Response {
    if !from_this_device(req.headers()) {
        return (StatusCode::FORBIDDEN, Json(json!({ "error": "only for programs on this device" }))).into_response();
    }
    next.run(req).await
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_static(v));
        }
        h
    }

    #[test]
    fn the_deck_plugin_gets_in() {
        assert!(from_this_device(&headers(&[("host", "127.0.0.1:7284")])));
        assert!(from_this_device(&headers(&[("host", "localhost:7284"), ("user-agent", "Python-urllib/3.12")])));
    }

    #[test]
    fn a_website_does_not() {
        // A page on any site that posts to the API, as fetch() does.
        assert!(!from_this_device(&headers(&[("host", "127.0.0.1:7284"), ("origin", "https://evil.example")])));
        assert!(!from_this_device(&headers(&[("host", "127.0.0.1:7284"), ("sec-fetch-site", "cross-site")])));
        // DNS rebinding: the site's own name now points at 127.0.0.1.
        assert!(!from_this_device(&headers(&[("host", "evil.example:7284")])));
        assert!(!from_this_device(&headers(&[])));
    }
}
