//! Sign in to the web console with an OpenID Connect provider, made for Pocket ID but standard:
//! authorization code flow with PKCE, state and nonce, and the ID token checked against the
//! provider's keys. Set up in Settings → Sign-in, or with `SAVESYNC_OIDC_*` variables.

use crate::db;
use crate::state::Shared;
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The path the provider sends people back to, under the server's address.
pub const CALLBACK_PATH: &str = "/api/auth/oidc/callback";
const META_KEY: &str = "oidc";
/// How long someone has to sign in at the provider.
const PENDING_TTL: Duration = Duration::from_secs(10 * 60);
const MAX_PENDING: usize = 200;
const DISCOVERY_TTL: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct OidcConfig {
    /// The button says "Sign in with {name}", e.g. "Pocket ID" or "Felo ID".
    pub name: String,
    /// The provider's address, e.g. `https://id.example.com`.
    pub issuer: String,
    pub client_id: String,
    /// Empty for a public client (Pocket ID allows those with PKCE).
    #[serde(default)]
    pub client_secret: String,
    /// Who may sign in: emails, user names or groups. Empty: everyone the provider lets through
    /// (in Pocket ID: the client's allowed user groups).
    #[serde(default)]
    pub allowed: Vec<String>,
    /// The admin password still works next to the provider.
    #[serde(default = "yes")]
    pub password_login: bool,
}

fn yes() -> bool {
    true
}

impl OidcConfig {
    pub fn is_set(&self) -> bool {
        !self.issuer.is_empty() && !self.client_id.is_empty()
    }
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// From `SAVESYNC_OIDC_*`, when set there. Then the web console shows it but cannot change it.
pub fn from_env() -> Option<OidcConfig> {
    let issuer = env("SAVESYNC_OIDC_ISSUER")?;
    Some(OidcConfig {
        name: env("SAVESYNC_OIDC_NAME").unwrap_or_else(|| "Pocket ID".into()),
        issuer: issuer.trim_end_matches('/').to_string(),
        client_id: env("SAVESYNC_OIDC_CLIENT_ID").unwrap_or_default(),
        client_secret: env("SAVESYNC_OIDC_CLIENT_SECRET").unwrap_or_default(),
        allowed: env("SAVESYNC_OIDC_ALLOWED")
            .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default(),
        password_login: env("SAVESYNC_OIDC_PASSWORD_LOGIN").map(|v| !matches!(v.to_lowercase().as_str(), "0" | "false" | "no" | "off")).unwrap_or(true),
    })
}

/// The configuration in use: the environment first, then what the web console saved.
pub fn config(s: &Shared) -> Option<OidcConfig> {
    if let Some(c) = from_env() {
        return Some(c);
    }
    let raw = db::meta_get(&s.db(), META_KEY).ok()??;
    serde_json::from_str::<OidcConfig>(&raw).ok().filter(|c| c.is_set())
}

pub fn save(s: &Shared, c: &OidcConfig) -> Result<()> {
    db::meta_set(&s.db(), META_KEY, &serde_json::to_string(c)?)?;
    s.oidc.forget();
    Ok(())
}

pub fn remove(s: &Shared) -> Result<()> {
    db::meta_delete(&s.db(), META_KEY)?;
    s.oidc.forget();
    Ok(())
}

/// Whether the admin password may be used to sign in (and to pair devices). Only off when a
/// provider is set up and the password was turned off. `SAVESYNC_PASSWORD_LOGIN=true` always
/// turns it back on, for when the provider is down.
pub fn password_allowed(s: &Shared) -> bool {
    if env("SAVESYNC_PASSWORD_LOGIN").is_some_and(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes" | "on")) {
        return true;
    }
    config(s).is_none_or(|c| c.password_login)
}

// ---- the provider ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
    #[serde(default)]
    pub token_endpoint_auth_methods_supported: Vec<String>,
    #[serde(default)]
    pub scopes_supported: Vec<String>,
}

#[derive(Debug)]
struct Pending {
    nonce: String,
    verifier: String,
    redirect_uri: String,
    return_to: String,
    created: Instant,
}

/// What the server keeps in memory: the provider's settings and keys, and sign-ins on their way.
#[derive(Default)]
pub struct Oidc {
    discovery: Mutex<Option<(String, Discovery, Instant)>>,
    jwks: Mutex<Option<(String, jsonwebtoken::jwk::JwkSet, Instant)>>,
    pending: Mutex<HashMap<String, Pending>>,
    /// The provider (issuer, client id) someone signed in with since the server started. The
    /// password can only be turned off after that, so nobody locks themselves out.
    worked: Mutex<Option<(String, String)>>,
}

impl Oidc {
    fn forget(&self) {
        *self.discovery.lock().unwrap() = None;
        *self.jwks.lock().unwrap() = None;
    }

    pub fn worked_with(&self, c: &OidcConfig) -> bool {
        self.worked.lock().unwrap().as_ref().is_some_and(|(i, id)| *i == c.issuer && *id == c.client_id)
    }
}

/// Reads `{issuer}/.well-known/openid-configuration` and checks that it belongs to the issuer.
pub async fn discover(http: &reqwest::Client, issuer: &str) -> Result<Discovery> {
    let issuer = issuer.trim_end_matches('/');
    let url = format!("{issuer}/.well-known/openid-configuration");
    let resp = http.get(&url).timeout(Duration::from_secs(10)).send().await.with_context(|| format!("{issuer} is not reachable"))?;
    if !resp.status().is_success() {
        bail!("{issuer} is not an OpenID Connect provider (its settings answer {})", resp.status());
    }
    let d: Discovery = resp.json().await.map_err(|_| anyhow!("{issuer} is not an OpenID Connect provider"))?;
    if d.issuer.trim_end_matches('/') != issuer {
        bail!("the provider calls itself {}, not {issuer}", d.issuer);
    }
    for (what, u) in [("sign-in", &d.authorization_endpoint), ("token", &d.token_endpoint), ("key", &d.jwks_uri)] {
        if !(u.starts_with("https://") || u.starts_with("http://")) {
            bail!("the provider's {what} address is not a web address");
        }
    }
    Ok(d)
}

async fn discovery(s: &Shared, c: &OidcConfig) -> Result<Discovery> {
    if let Some((issuer, d, at)) = s.oidc.discovery.lock().unwrap().as_ref() {
        if *issuer == c.issuer && at.elapsed() < DISCOVERY_TTL {
            return Ok(d.clone());
        }
    }
    let d = discover(&s.http, &c.issuer).await?;
    *s.oidc.discovery.lock().unwrap() = Some((c.issuer.clone(), d.clone(), Instant::now()));
    Ok(d)
}

async fn jwks(s: &Shared, d: &Discovery, fresh: bool) -> Result<jsonwebtoken::jwk::JwkSet> {
    if !fresh {
        if let Some((uri, set, at)) = s.oidc.jwks.lock().unwrap().as_ref() {
            if *uri == d.jwks_uri && at.elapsed() < DISCOVERY_TTL {
                return Ok(set.clone());
            }
        }
    }
    let set: jsonwebtoken::jwk::JwkSet = s
        .http
        .get(&d.jwks_uri)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .context("the provider's keys are not reachable")?
        .error_for_status()?
        .json()
        .await
        .context("the provider's keys are not readable")?;
    *s.oidc.jwks.lock().unwrap() = Some((d.jwks_uri.clone(), set.clone(), Instant::now()));
    Ok(set)
}

// ---- sign-in --------------------------------------------------------------------------------

/// Starts a sign-in: remembers it and returns the provider's address to send the browser to.
/// `base`: the server's public address; `return_to`: a page of the console to come back to.
pub async fn start(s: &Shared, base: &str, return_to: &str) -> Result<String> {
    let c = config(s).ok_or_else(|| anyhow!("sign-in with a provider is not set up"))?;
    let d = discovery(s, &c).await?;
    let state = crate::auth::random_token(16);
    let nonce = crate::auth::random_token(16);
    let verifier = crate::auth::random_token(32);
    let challenge = URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()));
    let redirect_uri = format!("{base}{CALLBACK_PATH}");
    let return_to = safe_return(return_to);
    {
        let mut p = s.oidc.pending.lock().unwrap();
        p.retain(|_, v| v.created.elapsed() < PENDING_TTL);
        if p.len() >= MAX_PENDING {
            bail!("too many sign-ins at once, try again in a few minutes");
        }
        p.insert(state.clone(), Pending { nonce: nonce.clone(), verifier, redirect_uri: redirect_uri.clone(), return_to, created: Instant::now() });
    }
    // Groups only when the provider has them (Pocket ID does), for the allowed list.
    let mut scope = "openid profile email".to_string();
    if d.scopes_supported.iter().any(|s| s == "groups") {
        scope.push_str(" groups");
    }
    let mut url = reqwest::Url::parse(&d.authorization_endpoint).context("bad sign-in address")?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &c.client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("scope", &scope)
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    Ok(url.into())
}

/// Only a page of the console: "/settings", never another site.
fn safe_return(r: &str) -> String {
    let ok = r.starts_with('/') && !r.starts_with("//") && r.len() < 200 && r.chars().all(|c| c.is_ascii_alphanumeric() || "/-_".contains(c));
    if ok { r.to_string() } else { "/".to_string() }
}

/// Who signed in.
#[derive(Debug, Clone, Deserialize)]
pub struct Claims {
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub preferred_username: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    nonce: Option<String>,
}

impl Claims {
    pub fn display(&self) -> String {
        self.name.clone().or_else(|| self.preferred_username.clone()).or_else(|| self.email.clone()).unwrap_or_else(|| self.sub.clone())
    }
}

/// Finishes a sign-in: checks `state`, trades the code for tokens and checks the ID token.
/// Returns who signed in and the console page to go back to.
pub async fn finish(s: &Shared, state: &str, code: &str) -> Result<(Claims, String)> {
    let pending = s
        .oidc
        .pending
        .lock()
        .unwrap()
        .remove(state)
        .filter(|p| p.created.elapsed() < PENDING_TTL)
        .ok_or_else(|| anyhow!("this sign-in expired or was already used. Try again."))?;
    let c = config(s).ok_or_else(|| anyhow!("sign-in with a provider is not set up"))?;
    let d = discovery(s, &c).await?;

    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code.to_string()),
        ("redirect_uri", pending.redirect_uri.clone()),
        ("code_verifier", pending.verifier.clone()),
    ];
    let mut req = s.http.post(&d.token_endpoint).timeout(Duration::from_secs(15));
    let basic = d.token_endpoint_auth_methods_supported.is_empty()
        || d.token_endpoint_auth_methods_supported.iter().any(|m| m == "client_secret_basic");
    if c.client_secret.is_empty() {
        form.push(("client_id", c.client_id.clone()));
    } else if basic {
        req = req.basic_auth(form_encode(&c.client_id), Some(form_encode(&c.client_secret)));
    } else {
        form.push(("client_id", c.client_id.clone()));
        form.push(("client_secret", c.client_secret.clone()));
    }
    let resp = req.form(&form).send().await.context("the provider is not reachable")?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        let why = body.get("error_description").or_else(|| body.get("error")).and_then(|v| v.as_str()).unwrap_or("");
        bail!("the provider did not accept the sign-in ({status}{}{why})", if why.is_empty() { "" } else { ": " });
    }
    #[derive(Deserialize)]
    struct Tokens {
        id_token: String,
    }
    let tokens: Tokens = resp.json().await.context("the provider sent no ID token")?;
    let claims = verify_id_token(s, &d, &c, &tokens.id_token).await?;
    if claims.nonce.as_deref() != Some(pending.nonce.as_str()) {
        bail!("the sign-in does not match (nonce)");
    }
    if !allowed(&c, &claims) {
        bail!("{} may not use this SaveSync server", claims.display());
    }
    *s.oidc.worked.lock().unwrap() = Some((c.issuer.clone(), c.client_id.clone()));
    Ok((claims, pending.return_to))
}

/// RFC 6749 2.3.1: client id and secret are form-encoded before they go into Basic auth.
fn form_encode(v: &str) -> String {
    url_encode(v)
}

fn url_encode(v: &str) -> String {
    v.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Checks the ID token's signature with the provider's keys, and its issuer, audience and time.
async fn verify_id_token(s: &Shared, d: &Discovery, c: &OidcConfig, token: &str) -> Result<Claims> {
    use jsonwebtoken::{Algorithm, DecodingKey, Validation};
    let header = jsonwebtoken::decode_header(token).context("the ID token is not readable")?;
    // Only signatures with a public key: never "none" and never a shared secret.
    if matches!(header.alg, Algorithm::HS256 | Algorithm::HS384 | Algorithm::HS512) {
        bail!("the ID token is signed with {:?}; use RS256 or ES256", header.alg);
    }
    let find = |set: &jsonwebtoken::jwk::JwkSet| match &header.kid {
        Some(kid) => set.find(kid).cloned(),
        None if set.keys.len() == 1 => set.keys.first().cloned(),
        None => None,
    };
    let mut key = find(&jwks(s, d, false).await?);
    if key.is_none() {
        // The provider may have rotated its keys.
        key = find(&jwks(s, d, true).await?);
    }
    let key = key.ok_or_else(|| anyhow!("the ID token is signed with an unknown key"))?;
    let key = DecodingKey::from_jwk(&key).context("the provider's key is not usable")?;
    let mut v = Validation::new(header.alg);
    v.set_audience(&[&c.client_id]);
    v.set_issuer(&[d.issuer.as_str(), d.issuer.trim_end_matches('/')]);
    v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    v.leeway = 60;
    let data = jsonwebtoken::decode::<Claims>(token, &key, &v).map_err(|e| anyhow!("the ID token is not valid: {e}"))?;
    Ok(data.claims)
}

fn allowed(c: &OidcConfig, who: &Claims) -> bool {
    if c.allowed.is_empty() {
        return true;
    }
    let mut names: Vec<String> = vec![who.sub.clone()];
    names.extend(who.email.clone());
    names.extend(who.preferred_username.clone());
    names.extend(who.groups.iter().cloned());
    c.allowed.iter().any(|a| names.iter().any(|n| n.eq_ignore_ascii_case(a)))
}

// ---- HTTP ---------------------------------------------------------------------------------------

use crate::auth::Admin;
use crate::error::{AppError, AppResult};
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Json, Router};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/auth/methods", get(methods))
        .route("/auth/oidc/start", get(http_start))
        .route("/auth/oidc/callback", get(http_callback))
        .route("/oidc", get(get_config).put(put_config).delete(delete_config))
}

/// How the web console can be signed in to. Public: the sign-in page asks before anyone signs in.
async fn methods(State(s): State<Shared>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "password": password_allowed(&s),
        "oidc": config(&s).map(|c| serde_json::json!({ "name": c.name })),
    }))
}

#[derive(Deserialize)]
struct StartQuery {
    #[serde(default)]
    return_to: String,
}

/// Back to the console's sign-in page, which shows the message.
fn fail_redirect(base: &str, msg: &str) -> Response {
    Redirect::to(&format!("{base}/?sso_error={}", url_encode(msg))).into_response()
}

async fn http_start(State(s): State<Shared>, headers: HeaderMap, Query(q): Query<StartQuery>) -> Response {
    let base = crate::public::base_url(&s.cfg, &headers);
    match start(&s, &base, &q.return_to).await {
        Ok(url) => Redirect::to(&url).into_response(),
        Err(e) => {
            tracing::warn!("sign-in with a provider: {e:#}");
            fail_redirect(&base, &format!("{e:#}"))
        }
    }
}

#[derive(Deserialize)]
struct CallbackQuery {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

async fn http_callback(State(s): State<Shared>, headers: HeaderMap, Query(q): Query<CallbackQuery>) -> Response {
    let base = crate::public::base_url(&s.cfg, &headers);
    if let Some(e) = q.error {
        // Cancelled or refused at the provider.
        s.oidc.pending.lock().unwrap().remove(&q.state);
        return fail_redirect(&base, &q.error_description.unwrap_or(e));
    }
    match finish(&s, &q.state, &q.code).await {
        Ok((who, return_to)) => {
            let cookie = match crate::api::session_cookie_header(&s, &headers) {
                Ok(c) => c,
                Err(_) => return fail_redirect(&base, "could not start a session"),
            };
            let name = config(&s).map(|c| c.name).unwrap_or_default();
            let _ = db::log(&s.db(), "signin", None, Some("Web console"), &format!("{} signed in with {name}", who.display()));
            tracing::info!("{} signed in with {name}", who.display());
            let mut resp = Redirect::to(&format!("{base}/#{return_to}")).into_response();
            resp.headers_mut().insert(header::SET_COOKIE, cookie);
            resp
        }
        Err(e) => {
            tracing::warn!("sign-in with a provider failed: {e:#}");
            fail_redirect(&base, &format!("{e:#}"))
        }
    }
}

/// The settings for the console, without the secret.
#[derive(Serialize)]
struct ConfigView {
    name: String,
    issuer: String,
    client_id: String,
    secret_set: bool,
    allowed: Vec<String>,
    password_login: bool,
    /// Set in docker-compose.yml: the console only shows it.
    from_env: bool,
    /// What to enter at the provider as the callback (redirect) URL.
    callback_url: String,
    /// Someone signed in with it since the server started.
    worked: bool,
}

fn view(s: &Shared, headers: &HeaderMap) -> ConfigView {
    let env = from_env();
    let c = config(s).unwrap_or_default();
    ConfigView {
        name: if c.name.is_empty() { "Pocket ID".into() } else { c.name.clone() },
        issuer: c.issuer.clone(),
        client_id: c.client_id.clone(),
        secret_set: !c.client_secret.is_empty(),
        allowed: c.allowed.clone(),
        password_login: c.password_login || !c.is_set(),
        from_env: env.is_some(),
        callback_url: format!("{}{CALLBACK_PATH}", crate::public::base_url(&s.cfg, headers)),
        worked: c.is_set() && s.oidc.worked_with(&c),
    }
}

async fn get_config(State(s): State<Shared>, _: Admin, headers: HeaderMap) -> Json<ConfigView> {
    Json(view(&s, &headers))
}

#[derive(Deserialize)]
struct ConfigBody {
    name: String,
    issuer: String,
    client_id: String,
    /// Empty keeps the secret that is set. `clear_secret` removes it (a public client).
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    clear_secret: bool,
    #[serde(default)]
    allowed: Vec<String>,
    #[serde(default = "yes")]
    password_login: bool,
}

async fn put_config(State(s): State<Shared>, _: Admin, headers: HeaderMap, Json(b): Json<ConfigBody>) -> AppResult<Json<ConfigView>> {
    if from_env().is_some() {
        return Err(AppError::Forbidden("sign-in is set in docker-compose.yml (SAVESYNC_OIDC_*), change it there".into()));
    }
    let issuer = b.issuer.trim().trim_end_matches('/').to_string();
    if !(issuer.starts_with("https://") || issuer.starts_with("http://")) {
        return Err(AppError::BadRequest("the provider's address starts with https://".into()));
    }
    if b.client_id.trim().is_empty() {
        return Err(AppError::BadRequest("enter the client ID from the provider".into()));
    }
    // Check the provider now, so a typo shows here and not at the next sign-in.
    discover(&s.http, &issuer).await.map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    let old = config(&s).unwrap_or_default();
    let client_secret = if b.clear_secret {
        String::new()
    } else if b.client_secret.trim().is_empty() {
        old.client_secret.clone()
    } else {
        b.client_secret.trim().to_string()
    };
    let name = b.name.trim();
    let c = OidcConfig {
        name: if name.is_empty() { "Pocket ID".into() } else { name.chars().take(40).collect() },
        issuer,
        client_id: b.client_id.trim().to_string(),
        client_secret,
        allowed: b.allowed.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect(),
        password_login: b.password_login,
    };
    if !c.password_login && !s.oidc.worked_with(&c) {
        return Err(AppError::BadRequest(format!(
            "sign in once with {} first, then turn the password off. So you cannot lock yourself out.",
            c.name
        )));
    }
    save(&s, &c)?;
    Ok(Json(view(&s, &headers)))
}

async fn delete_config(State(s): State<Shared>, _: Admin, headers: HeaderMap) -> AppResult<Json<ConfigView>> {
    if from_env().is_some() {
        return Err(AppError::Forbidden("sign-in is set in docker-compose.yml (SAVESYNC_OIDC_*), change it there".into()));
    }
    remove(&s)?;
    Ok(Json(view(&s, &headers)))
}

#[cfg(test)]
mod tests;
