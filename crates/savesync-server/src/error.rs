use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

#[derive(Debug)]
pub enum AppError {
    BadRequest(String),
    Unauthorized,
    Forbidden(String),
    NotFound(String),
    Conflict(Option<String>),
    Unavailable(String),
    Internal(anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, body) = match self {
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, serde_json::json!({ "error": m })),
            AppError::Unauthorized => (StatusCode::UNAUTHORIZED, serde_json::json!({ "error": "not signed in" })),
            AppError::Forbidden(m) => (StatusCode::FORBIDDEN, serde_json::json!({ "error": m })),
            AppError::NotFound(m) => (StatusCode::NOT_FOUND, serde_json::json!({ "error": m })),
            AppError::Conflict(head) => (
                StatusCode::CONFLICT,
                serde_json::json!({ "error": "the current checkpoint changed meanwhile", "head": head }),
            ),
            AppError::Unavailable(m) => (StatusCode::SERVICE_UNAVAILABLE, serde_json::json!({ "error": m })),
            AppError::Internal(e) => {
                tracing::error!("{e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, serde_json::json!({ "error": format!("{e:#}") }))
            }
        };
        (status, Json(body)).into_response()
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        AppError::Internal(e)
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        AppError::Internal(e.into())
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Internal(e.into())
    }
}

impl From<tokio::task::JoinError> for AppError {
    fn from(e: tokio::task::JoinError) -> Self {
        AppError::Internal(e.into())
    }
}

pub fn not_found(what: &str) -> AppError {
    AppError::NotFound(format!("{what} not found"))
}
