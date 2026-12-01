//! HTTP client for the SaveSync server API.

use crate::model::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("server not reachable: {0}")]
    Network(String),
    #[error("not authorised (device removed or wrong password)")]
    Unauthorized,
    #[error("the save changed on the server meanwhile")]
    Conflict { head: Option<String> },
    #[error("{0}")]
    NotFound(String),
    #[error("server error {status}: {message}")]
    Http { status: u16, message: String },
}

impl ApiError {
    pub fn is_offline(&self) -> bool {
        matches!(self, ApiError::Network(_))
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    token: Option<String>,
}

impl Client {
    pub fn new(base: &str, token: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(600))
            .user_agent(concat!("savesync/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client");
        Client { http, base: base.trim_end_matches('/').to_string(), token }
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api{}", self.base, path)
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut rb = self.http.request(method, self.url(path));
        if let Some(t) = &self.token {
            rb = rb.bearer_auth(t);
        }
        rb
    }

    async fn send(&self, rb: reqwest::RequestBuilder) -> ApiResult<reqwest::Response> {
        let resp = rb.send().await.map_err(|e| ApiError::Network(root_cause(&e)))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let text = resp.text().await.unwrap_or_default();
        let message = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from))
            .unwrap_or(text.clone());
        Err(match status.as_u16() {
            401 | 403 => ApiError::Unauthorized,
            404 => ApiError::NotFound(message),
            409 => ApiError::Conflict { head: serde_json::from_str::<ConflictBody>(&text).ok().and_then(|c| c.head) },
            s => ApiError::Http { status: s, message },
        })
    }

    async fn json<T: DeserializeOwned>(&self, rb: reqwest::RequestBuilder) -> ApiResult<T> {
        let resp = self.send(rb).await?;
        resp.json::<T>().await.map_err(|e| ApiError::Http { status: 200, message: format!("invalid response: {e}") })
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        self.json(self.request(reqwest::Method::GET, path)).await
    }

    pub async fn post<B: Serialize + ?Sized, T: DeserializeOwned>(&self, path: &str, body: &B) -> ApiResult<T> {
        self.json(self.request(reqwest::Method::POST, path).json(body)).await
    }

    /// Generic passthrough used by the desktop UI.
    pub async fn raw(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> ApiResult<serde_json::Value> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET);
        let mut rb = self.request(method, path);
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let resp = self.send(rb).await?;
        let bytes = resp.bytes().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if bytes.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|e| ApiError::Http { status: 200, message: e.to_string() })
    }

    /// PUT with a raw body (cover images), JSON response.
    pub async fn raw_put(&self, path: &str, data: Vec<u8>) -> ApiResult<serde_json::Value> {
        let resp = self.send(self.request(reqwest::Method::PUT, path).body(data)).await?;
        resp.json().await.map_err(|e| ApiError::Http { status: 200, message: e.to_string() })
    }

    pub async fn raw_bytes(&self, path: &str) -> ApiResult<Vec<u8>> {
        let resp = self.send(self.request(reqwest::Method::GET, path)).await?;
        Ok(resp.bytes().await.map_err(|e| ApiError::Network(e.to_string()))?.to_vec())
    }

    // ---- typed endpoints ---------------------------------------------------

    pub async fn info(&self) -> ApiResult<ServerInfo> {
        self.get("/info").await
    }

    pub async fn pair(&self, req: &PairRequest) -> ApiResult<PairResponse> {
        self.post("/pair", req).await
    }

    pub async fn games(&self) -> ApiResult<Vec<Game>> {
        self.get("/games").await
    }

    pub async fn resolve(&self, req: &ResolveRequest) -> ApiResult<Game> {
        self.post("/games/resolve", req).await
    }

    pub async fn snapshot(&self, game: &str, id: &str) -> ApiResult<SnapshotDetail> {
        self.get(&format!("/games/{game}/snapshots/{id}")).await
    }

    pub async fn create_snapshot(&self, game: &str, req: &CreateSnapshotRequest) -> ApiResult<Snapshot> {
        self.post(&format!("/games/{game}/snapshots"), req).await
    }

    pub async fn restore(&self, game: &str, snapshot: &str) -> ApiResult<Snapshot> {
        self.post(&format!("/games/{game}/snapshots/{snapshot}/restore"), &serde_json::json!({})).await
    }

    pub async fn missing_blobs(&self, hashes: Vec<String>) -> ApiResult<Vec<String>> {
        let r: CheckBlobsResponse = self.post("/blobs/check", &CheckBlobsRequest { hashes }).await?;
        Ok(r.missing)
    }

    pub async fn put_blob(&self, hash: &str, data: Vec<u8>) -> ApiResult<()> {
        self.send(self.request(reqwest::Method::PUT, &format!("/blobs/{hash}")).body(data)).await?;
        Ok(())
    }

    pub async fn get_blob(&self, hash: &str) -> ApiResult<Vec<u8>> {
        self.raw_bytes(&format!("/blobs/{hash}")).await
    }

    pub async fn report(&self, kind: &str, game_id: Option<&str>, message: &str) -> ApiResult<()> {
        let body = ReportActivity { kind: kind.into(), game_id: game_id.map(String::from), message: message.into() };
        let _: serde_json::Value = self.post("/activity", &body).await?;
        Ok(())
    }

    /// Compact Ludusavi index. Returns `None` when `etag` is still current.
    pub async fn ludusavi(&self, etag: Option<&str>) -> ApiResult<Option<(Vec<u8>, Option<String>)>> {
        let mut rb = self.request(reqwest::Method::GET, "/meta/ludusavi");
        if let Some(e) = etag {
            rb = rb.header(reqwest::header::IF_NONE_MATCH, e);
        }
        let resp = rb.send().await.map_err(|e| ApiError::Network(root_cause(&e)))?;
        match resp.status().as_u16() {
            304 => Ok(None),
            200 => {
                let etag = resp.headers().get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).map(String::from);
                let bytes = resp.bytes().await.map_err(|e| ApiError::Network(e.to_string()))?;
                Ok(Some((bytes.to_vec(), etag)))
            }
            503 => Err(ApiError::NotFound("the server is still downloading the game database".into())),
            401 | 403 => Err(ApiError::Unauthorized),
            s => Err(ApiError::Http { status: s, message: "could not load the game database".into() }),
        }
    }
}

fn root_cause(e: &reqwest::Error) -> String {
    use std::error::Error;
    let mut msg = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        msg = s.to_string();
        src = s.source();
    }
    msg
}
