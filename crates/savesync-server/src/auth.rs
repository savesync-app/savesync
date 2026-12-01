//! Who is calling: the admin (browser session cookie) or a paired device (bearer token).

use crate::db;
use crate::error::AppError;
use crate::state::Shared;
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::header;
use rand::Rng;

pub const SESSION_COOKIE: &str = "savesync_session";
pub const SESSION_TTL_MS: i64 = 30 * 24 * 3600 * 1000;

#[derive(Debug, Clone)]
pub enum Principal {
    Admin,
    Device { id: String, name: String },
}

impl Principal {
    pub fn device_name(&self) -> String {
        match self {
            Principal::Admin => "Web console".into(),
            Principal::Device { name, .. } => name.clone(),
        }
    }
    pub fn device_id(&self) -> Option<&str> {
        match self {
            Principal::Admin => None,
            Principal::Device { id, .. } => Some(id),
        }
    }
}

/// Any signed-in caller.
pub struct Auth(pub Principal);

/// Only the admin (web console session).
pub struct Admin;

pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill(&mut buf[..]);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn token_hash(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

pub fn hash_password(pw: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| anyhow::anyhow!("{e}"))
}

pub fn verify_password(state: &Shared, pw: &str) -> bool {
    let Ok(Some(hash)) = db::meta_get(&state.db(), "admin_password") else { return false };
    PasswordHash::new(&hash).map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false)
}

pub fn needs_setup(state: &Shared) -> bool {
    matches!(db::meta_get(&state.db(), "admin_password"), Ok(None))
}

fn cookie_token(parts: &Parts) -> Option<String> {
    let header = parts.headers.get(header::COOKIE)?.to_str().ok()?;
    header.split(';').find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == SESSION_COOKIE).then(|| v.to_string())
    })
}

fn bearer(parts: &Parts) -> Option<String> {
    let h = parts.headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    h.strip_prefix("Bearer ").map(|t| t.trim().to_string())
}

pub fn principal(parts: &Parts, state: &Shared) -> Option<Principal> {
    if let Some(token) = bearer(parts) {
        let conn = state.db();
        let device = db::device_by_token(&conn, &token_hash(&token)).ok()??;
        let _ = db::device_touch(&conn, &device.id);
        return Some(Principal::Device { id: device.id, name: device.name });
    }
    if let Some(token) = cookie_token(parts) {
        if db::session_valid(&state.db(), &token_hash(&token)).unwrap_or(false) {
            return Some(Principal::Admin);
        }
    }
    None
}

pub fn session_token(parts: &Parts) -> Option<String> {
    cookie_token(parts)
}

impl FromRequestParts<Shared> for Auth {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, Self::Rejection> {
        principal(parts, state).map(Auth).ok_or(AppError::Unauthorized)
    }
}

impl FromRequestParts<Shared> for Admin {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, Self::Rejection> {
        match principal(parts, state) {
            Some(Principal::Admin) => Ok(Admin),
            Some(_) => Err(AppError::Forbidden("this needs the web console (admin)".into())),
            None => Err(AppError::Unauthorized),
        }
    }
}

/// `secure`: the browser came over https (maybe through a reverse proxy), so the cookie never
/// travels over plain http.
pub fn session_cookie(token: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{secure}", SESSION_TTL_MS / 1000)
}

pub fn clear_cookie() -> String {
    format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0")
}

/// Six characters without look-alikes (no 0/O, 1/I/L).
pub fn pairing_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    (0..6).map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char).collect()
}
