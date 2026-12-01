//! The address people use to reach the server, also behind a reverse proxy: for links the server
//! hands out (the sign-in callback) and for secure cookies.

use crate::state::ServerConfig;
use axum::http::HeaderMap;

/// What the browser has in its address bar up to the web console, without a trailing slash.
/// `SAVESYNC_PUBLIC_URL` when set. Otherwise what a reverse proxy says in `Forwarded` or
/// `X-Forwarded-*`, then the `Host` header.
pub fn base_url(cfg: &ServerConfig, h: &HeaderMap) -> String {
    if let Some(url) = &cfg.public_url {
        return url.clone();
    }
    let forwarded = forwarded(h);
    let proto = forwarded
        .iter()
        .find(|(k, _)| k == "proto")
        .map(|(_, v)| v.clone())
        .or_else(|| first(h, "x-forwarded-proto"))
        .filter(|p| p == "http" || p == "https")
        .unwrap_or_else(|| "http".into());
    let host = forwarded
        .iter()
        .find(|(k, _)| k == "host")
        .map(|(_, v)| v.clone())
        .or_else(|| first(h, "x-forwarded-host"))
        .or_else(|| first(h, "host"))
        .filter(|v| valid_host(v))
        .unwrap_or_else(|| cfg.bind.to_string());
    let host = match first(h, "x-forwarded-port") {
        Some(port) if !host.contains(':') && port.chars().all(|c| c.is_ascii_digit()) && !default_port(&proto, &port) => {
            format!("{host}:{port}")
        }
        _ => host,
    };
    let prefix = first(h, "x-forwarded-prefix").filter(|p| valid_path(p)).unwrap_or_default();
    format!("{proto}://{host}{}{}", prefix.trim_end_matches('/'), cfg.base_path)
}

/// True when the browser talks https to us (or to the proxy in front of us).
pub fn is_https(cfg: &ServerConfig, h: &HeaderMap) -> bool {
    base_url(cfg, h).starts_with("https://")
}

fn first(h: &HeaderMap, name: &str) -> Option<String> {
    let v = h.get(name)?.to_str().ok()?;
    let v = v.split(',').next()?.trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// The first element of an RFC 7239 `Forwarded` header, as lowercase keys and plain values.
fn forwarded(h: &HeaderMap) -> Vec<(String, String)> {
    let Some(v) = h.get("forwarded").and_then(|v| v.to_str().ok()) else { return Vec::new() };
    let first = v.split(',').next().unwrap_or("");
    first
        .split(';')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().trim_matches('"').to_string()))
        })
        .collect()
}

fn default_port(proto: &str, port: &str) -> bool {
    (proto == "https" && port == "443") || (proto == "http" && port == "80")
}

/// A host name or IP with an optional port, nothing that could break out of a URL.
fn valid_host(v: &str) -> bool {
    !v.is_empty() && v.len() < 256 && v.chars().all(|c| c.is_ascii_alphanumeric() || "-.:[]_".contains(c))
}

fn valid_path(v: &str) -> bool {
    v.starts_with('/') && v.len() < 256 && v.chars().all(|c| c.is_ascii_alphanumeric() || "-._~/".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn cfg(base_path: &str, public_url: Option<&str>) -> ServerConfig {
        let mut c = ServerConfig::from_env();
        c.base_path = base_path.into();
        c.public_url = public_url.map(String::from);
        c
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn directly_on_the_lan() {
        let h = headers(&[("host", "nas.local:7283")]);
        assert_eq!(base_url(&cfg("", None), &h), "http://nas.local:7283");
        assert!(!is_https(&cfg("", None), &h));
    }

    #[test]
    fn behind_a_proxy() {
        let h = headers(&[("host", "savesync:7283"), ("x-forwarded-proto", "https"), ("x-forwarded-host", "saves.example.com")]);
        assert_eq!(base_url(&cfg("", None), &h), "https://saves.example.com");
        assert!(is_https(&cfg("", None), &h));

        let h = headers(&[("host", "savesync:7283"), ("forwarded", "for=1.2.3.4;proto=https;host=\"x.example.com\", for=5.6.7.8")]);
        assert_eq!(base_url(&cfg("", None), &h), "https://x.example.com");

        // Under a path, with the prefix stripped by the proxy or kept for SAVESYNC_BASE_PATH.
        let h = headers(&[("host", "example.com"), ("x-forwarded-proto", "https"), ("x-forwarded-prefix", "/savesync/")]);
        assert_eq!(base_url(&cfg("", None), &h), "https://example.com/savesync");
        let h = headers(&[("host", "example.com"), ("x-forwarded-proto", "https")]);
        assert_eq!(base_url(&cfg("/savesync", None), &h), "https://example.com/savesync");

        let h = headers(&[("host", "example.com"), ("x-forwarded-proto", "https"), ("x-forwarded-port", "8443")]);
        assert_eq!(base_url(&cfg("", None), &h), "https://example.com:8443");
    }

    #[test]
    fn the_configured_address_wins_and_odd_headers_are_ignored() {
        let h = headers(&[("host", "evil.example/x?"), ("x-forwarded-proto", "https")]);
        assert_eq!(base_url(&cfg("", Some("https://saves.example.com")), &h), "https://saves.example.com");
        assert!(!base_url(&cfg("", None), &h).contains("evil"));
    }
}
