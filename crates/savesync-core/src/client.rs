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
    /// The server now answers at another address (a reverse proxy redirects, e.g. to https).
    #[error("SaveSync moved to {0}")]
    Moved(String),
    /// Something in front of SaveSync (a reverse proxy) answered instead of SaveSync.
    #[error("{message}")]
    Proxy { message: String, offline: bool },
}

impl ApiError {
    pub fn is_offline(&self) -> bool {
        matches!(self, ApiError::Network(_) | ApiError::Proxy { offline: true, .. })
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
        Self::with_timeouts(base, token, Duration::from_secs(8), Duration::from_secs(600))
    }

    fn with_timeouts(base: &str, token: Option<String>, connect: Duration, total: Duration) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(connect)
            .timeout(total)
            .user_agent(concat!("savesync/", env!("CARGO_PKG_VERSION")))
            // Redirects are handled here: a POST that follows a redirect would turn into a GET.
            .redirect(reqwest::redirect::Policy::none())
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
        if status.is_redirection() {
            let location = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).unwrap_or("");
            return Err(moved(resp.url(), location));
        }
        let html = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/html"));
        if status.is_success() {
            if html {
                return Err(proxy_error(status.as_u16(), true));
            }
            return Ok(resp);
        }
        let text = resp.text().await.unwrap_or_default();
        // SaveSync always answers errors with JSON. Anything else came from a proxy in front of it.
        let Some(json) = serde_json::from_str::<serde_json::Value>(&text).ok().filter(|v| v.get("error").is_some()) else {
            return Err(proxy_error(status.as_u16(), html));
        };
        let message = json.get("error").and_then(|e| e.as_str()).unwrap_or_default().to_string();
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
            s @ 300..=399 => {
                let location = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).unwrap_or("");
                let _ = s;
                Err(moved(resp.url(), location))
            }
            503 => Err(ApiError::NotFound("the server is still downloading the game database".into())),
            401 | 403 => Err(ApiError::Unauthorized),
            s => Err(ApiError::Http { status: s, message: "could not load the game database".into() }),
        }
    }
}

/// A redirect from `from` (a URL under `<base>/api/`) to `location`: the new base, when the
/// redirect keeps the API path, as a reverse proxy does when it sends http to https.
fn moved(from: &reqwest::Url, location: &str) -> ApiError {
    let Ok(to) = from.join(location) else {
        return proxy_error(302, false);
    };
    let tail = from.path().find("/api/").map(|i| &from.path()[i..]).unwrap_or("");
    match to.path().strip_suffix(tail) {
        Some(prefix) if !tail.is_empty() && matches!(to.scheme(), "http" | "https") => {
            let mut base = to.clone();
            base.set_path(prefix);
            base.set_query(None);
            ApiError::Moved(base.as_str().trim_end_matches('/').to_string())
        }
        // Somewhere else entirely, most likely the login page of a proxy.
        _ => proxy_error(302, true),
    }
}

/// Explains what a reverse proxy in front of SaveSync did.
fn proxy_error(status: u16, html: bool) -> ApiError {
    let (message, offline) = match status {
        413 => ("The reverse proxy in front of SaveSync refused a big upload (413). Allow bigger requests, for example `client_max_body_size 0;` in nginx.".to_string(), false),
        502..=504 => (format!("The reverse proxy answers, but SaveSync behind it does not ({status}). Is the container running?"), true),
        401 | 403 | 407 => (format!("Something in front of SaveSync asks for a login ({status}). Let `/api` through without it: the apps sign in on their own."), false),
        _ if html => ("Got a web page instead of SaveSync. Check the address, or let `/api` through the login page of your reverse proxy.".to_string(), false),
        s => (format!("Something in front of SaveSync answered with {s}. Check the address and the reverse proxy."), false),
    };
    ApiError::Proxy { message, offline }
}

/// The addresses to try for what someone typed, best first. "nas" or an IP: SaveSync's own port
/// first. A domain: https first, as that is usually a reverse proxy.
pub fn candidate_urls(input: &str) -> Vec<String> {
    let s = input.trim().trim_end_matches('/');
    let (scheme, rest) = match s.split_once("://") {
        Some((sc, r)) => (Some(sc.to_ascii_lowercase()), r),
        None => (None, s),
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].trim_end_matches('/')),
        None => (rest, ""),
    };
    if host.is_empty() {
        return Vec::new();
    }
    let has_port = host.rsplit_once(':').is_some_and(|(h, p)| !h.ends_with(':') && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    let port = crate::DEFAULT_SERVER_PORT;
    let mut out = match (scheme.as_deref(), has_port) {
        (Some(sc), true) => vec![format!("{sc}://{host}{path}")],
        (Some("https"), false) => vec![format!("https://{host}{path}")],
        (Some(_), false) => vec![format!("http://{host}:{port}{path}"), format!("http://{host}{path}")],
        (None, true) => vec![format!("http://{host}{path}"), format!("https://{host}{path}")],
        (None, false) => {
            let name = host.trim_start_matches('[').trim_end_matches(']');
            let local = !name.contains('.') || name.parse::<std::net::IpAddr>().is_ok() || name.ends_with(".local") || name.ends_with(".lan");
            if local {
                vec![format!("http://{host}:{port}{path}"), format!("https://{host}{path}"), format!("http://{host}{path}")]
            } else {
                vec![format!("https://{host}{path}"), format!("http://{host}:{port}{path}"), format!("http://{host}{path}")]
            }
        }
    };
    out.dedup();
    out
}

/// Finds the SaveSync server behind what someone typed: with or without https, port or path,
/// directly or behind a reverse proxy. Returns the address that really answers, after redirects.
pub async fn discover(input: &str) -> ApiResult<(String, ServerInfo)> {
    let candidates = candidate_urls(input);
    let mut best: Option<ApiError> = None;
    for start in candidates {
        let mut base = start;
        for _ in 0..4 {
            let client = Client::with_timeouts(&base, None, Duration::from_secs(4), Duration::from_secs(10));
            match client.info().await {
                Ok(info) if info.app.as_deref().unwrap_or("savesync") == "savesync" && info.api > 0 => return Ok((base, info)),
                Ok(_) => break,
                Err(ApiError::Moved(to)) => base = to,
                Err(e) => {
                    // Keep the most telling error, the first one on a tie.
                    if best.as_ref().is_none_or(|b| telling(&e) > telling(b)) {
                        best = Some(e);
                    }
                    break;
                }
            }
        }
    }
    Err(best.unwrap_or_else(|| ApiError::Network("no address to try".into())))
}

/// How much an error says about the server behind an address. A proxy whose SaveSync is down,
/// or that asks for a login, says the most.
fn telling(e: &ApiError) -> u8 {
    match e {
        ApiError::Proxy { offline: true, .. } => 3,
        ApiError::Proxy { message, .. } if message.contains("asks for a login") => 2,
        ApiError::Network(_) => 0,
        _ => 1,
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn candidates_by_what_was_typed() {
        assert_eq!(candidate_urls("nas"), ["http://nas:7283", "https://nas", "http://nas"]);
        assert_eq!(candidate_urls("192.168.1.5"), ["http://192.168.1.5:7283", "https://192.168.1.5", "http://192.168.1.5"]);
        assert_eq!(candidate_urls("saves.example.com/"), ["https://saves.example.com", "http://saves.example.com:7283", "http://saves.example.com"]);
        assert_eq!(candidate_urls("example.com/savesync/"), ["https://example.com/savesync", "http://example.com:7283/savesync", "http://example.com/savesync"]);
        assert_eq!(candidate_urls("nas:9000"), ["http://nas:9000", "https://nas:9000"]);
        assert_eq!(candidate_urls("https://saves.example.com"), ["https://saves.example.com"]);
        assert_eq!(candidate_urls("http://nas"), ["http://nas:7283", "http://nas"]);
        assert_eq!(candidate_urls("HTTP://nas:7283/"), ["http://nas:7283"]);
        assert!(candidate_urls("  ").is_empty());
    }

    #[test]
    fn a_redirect_that_keeps_the_api_path_is_a_move() {
        let from = reqwest::Url::parse("http://saves.example.com/api/games").unwrap();
        match moved(&from, "https://saves.example.com/api/games") {
            ApiError::Moved(to) => assert_eq!(to, "https://saves.example.com"),
            e => panic!("{e}"),
        }
        let from = reqwest::Url::parse("http://nas:7283/api/info").unwrap();
        match moved(&from, "/savesync/api/info") {
            ApiError::Moved(to) => assert_eq!(to, "http://nas:7283/savesync"),
            e => panic!("{e}"),
        }
        // A login page is not a move.
        assert!(matches!(moved(&from, "https://auth.example.com/login?rd=x"), ApiError::Proxy { .. }));
    }

    /// A tiny web server: answers each path with a fixed response.
    async fn serve(routes: Vec<(&'static str, String)>) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                    let resp = routes
                        .iter()
                        .find(|(p, _)| *p == path)
                        .map(|(_, r)| r.clone())
                        .unwrap_or_else(|| "HTTP/1.1 404 Not Found\r\ncontent-type: text/html\r\ncontent-length: 9\r\n\r\nnot found".into());
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        port
    }

    fn json(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len())
    }

    const INFO: &str = r#"{"app":"savesync","name":"Home","version":"0.1.0","api":1,"needs_setup":false}"#;

    #[tokio::test]
    async fn discover_follows_a_proxy_to_the_real_address() {
        // The real server, behind a path prefix.
        let real = serve(vec![("/savesync/api/info", json(INFO))]).await;
        // The proxy: redirects to it, as an http to https redirect would.
        let to = format!("http://127.0.0.1:{real}/savesync/api/info");
        let proxy = serve(vec![("/savesync/api/info", format!("HTTP/1.1 301 Moved\r\nlocation: {to}\r\ncontent-length: 0\r\n\r\n"))]).await;
        let (url, info) = discover(&format!("127.0.0.1:{proxy}/savesync")).await.unwrap();
        assert_eq!(url, format!("http://127.0.0.1:{real}/savesync"));
        assert_eq!(info.name, "Home");
    }

    #[tokio::test]
    async fn discover_explains_what_the_proxy_did() {
        // A login page in front of the API.
        let login = serve(vec![(
            "/api/info",
            "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: 6\r\n\r\n<html>".into(),
        )])
        .await;
        let e = discover(&format!("http://127.0.0.1:{login}")).await.unwrap_err();
        assert!(e.to_string().contains("web page instead of SaveSync"), "{e}");

        // The proxy is up, SaveSync is not.
        let down = serve(vec![("/api/info", "HTTP/1.1 502 Bad Gateway\r\ncontent-length: 3\r\n\r\nbad".into())]).await;
        let e = discover(&format!("http://127.0.0.1:{down}")).await.unwrap_err();
        assert!(e.is_offline() && e.to_string().contains("does not (502)"), "{e}");

        // Another web app at that address is not SaveSync.
        let other = serve(vec![("/api/info", json(r#"{"app":"other","name":"x","version":"1","api":1,"needs_setup":false}"#))]).await;
        assert!(discover(&format!("http://127.0.0.1:{other}")).await.is_err());
    }

    #[tokio::test]
    async fn a_proxy_error_never_looks_like_a_removed_device() {
        let port = serve(vec![
            ("/api/games", "HTTP/1.1 401 Unauthorized\r\nwww-authenticate: Basic\r\ncontent-length: 0\r\n\r\n".into()),
            ("/api/info", "HTTP/1.1 413 Payload Too Large\r\ncontent-type: text/html\r\ncontent-length: 0\r\n\r\n".into()),
        ])
        .await;
        let c = Client::new(&format!("http://127.0.0.1:{port}"), Some("t".into()));
        let e = c.games().await.unwrap_err();
        assert!(matches!(e, ApiError::Proxy { .. }) && e.to_string().contains("asks for a login"), "{e}");
        let e = c.info().await.unwrap_err();
        assert!(e.to_string().contains("client_max_body_size"), "{e}");
    }
}
