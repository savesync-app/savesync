//! SaveSync server. Configuration is done with environment variables, see
//! `docker-compose.yml` for the full list.

mod api;
mod auth;
mod catalog;
mod covers;
mod db;
mod error;
mod maintenance;
mod meta;
mod oidc;
mod public;
mod retention;
mod state;
mod steam;
mod store;

use axum::http::{header, HeaderValue};
use axum::Router;
use state::{AppState, ServerConfig};
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("SAVESYNC_LOG").unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();

    let cfg = ServerConfig::from_env();
    let (state, meta_rx, changed_rx) = AppState::new(cfg.clone())?;

    if let Some(pw) = &cfg.admin_password {
        if auth::needs_setup(&state) {
            db::meta_set(&state.db(), "admin_password", &auth::hash_password(pw)?)?;
            tracing::info!("admin password set from SAVESYNC_ADMIN_PASSWORD");
        }
    }

    tokio::spawn(meta::ludusavi_loop(state.clone()));
    tokio::spawn(catalog::run(state.clone()));
    tokio::spawn(meta::meta_loop(state.clone(), meta_rx));
    tokio::spawn(maintenance::run(state.clone(), changed_rx));
    tokio::spawn(steam::run(state.clone()));

    let index = cfg.web.join("index.html");
    let web = ServeDir::new(&cfg.web).append_index_html_on_directories(true).fallback(ServeFile::new(&index));
    let mut app = Router::new().nest("/api", api::router(state.clone())).fallback_service(web);
    // Behind a reverse proxy that keeps the path (SAVESYNC_BASE_PATH=/savesync).
    if !cfg.base_path.is_empty() {
        // "/savesync" without the slash would load the console's files from the wrong folder.
        let to = format!("{}/", cfg.base_path);
        app = Router::new()
            .route(&cfg.base_path, axum::routing::get(move || async move { axum::response::Redirect::permanent(&to) }))
            .nest_service(&format!("{}/", cfg.base_path), app);
    }
    let app = app
        .layer(SetResponseHeaderLayer::if_not_present(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")))
        .layer(SetResponseHeaderLayer::if_not_present(header::REFERRER_POLICY, HeaderValue::from_static("same-origin")))
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http().on_failure(()));

    if !index.exists() {
        tracing::warn!("web console not found at {} (set SAVESYNC_WEB); the API still works", cfg.web.display());
    }
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    tracing::info!("SaveSync {} listening on http://{}{} (data: {})", env!("CARGO_PKG_VERSION"), cfg.bind, cfg.base_path, cfg.data.display());
    if auth::needs_setup(&state) {
        tracing::info!("first start: open the web console to choose the admin password");
    }
    axum::serve(listener, app).with_graceful_shutdown(shutdown()).await?;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutting down");
}
