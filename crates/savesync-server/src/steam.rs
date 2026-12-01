//! Steam Cloud: brings in saves that are newer in Steam Cloud than on the server, for example
//! after playing on GeForce Now or on a PC without SaveSync.
//!
//! The sign-in works like on steampowered.com: the Steam app on a phone scans a QR code. The
//! server keeps the sign-in token Steam gives for that, never a password. With it, the server
//! reads the Steam Cloud pages of the store (`account/remotestorage`), the same pages a browser
//! shows, and downloads the files that changed.

use crate::db::{self, SteamSeen};
use crate::state::Shared;
use anyhow::{anyhow, bail, Result};
use reqwest::header::{COOKIE, ORIGIN, REFERER, SET_COOKIE};
use savesync_core::model::{FileEntry, Game, SnapshotKind, SteamStatus};
use savesync_core::now_ms;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::Notify;

const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);
/// Bigger files are left out. Saves are rarely more than a few MB.
const MAX_FILE: u64 = 512 * 1024 * 1024;
/// How long a QR code waits for the phone.
const QR_TIMEOUT_MS: i64 = 5 * 60 * 1000;
/// How checkpoints from Steam Cloud show up: as if Steam Cloud were a device.
const DEVICE: (&str, &str) = ("steam-cloud", "Steam Cloud");
const COMMUNITY: &str = "https://steamcommunity.com";

/// Where Steam is. `SAVESYNC_STEAM_BASE` puts all three on one fake server for tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub api: String,
    pub login: String,
    pub store: String,
}

impl Endpoints {
    pub fn new(base: Option<&str>) -> Self {
        match base {
            Some(b) => {
                let b = b.trim_end_matches('/');
                Endpoints { api: format!("{b}/api"), login: format!("{b}/login"), store: format!("{b}/store") }
            }
            None => Endpoints {
                api: "https://api.steampowered.com".into(),
                login: "https://login.steampowered.com".into(),
                store: "https://store.steampowered.com".into(),
            },
        }
    }
}

/// Steam no longer accepts the sign-in: the user has to scan a new QR code.
#[derive(Debug)]
struct SignedOut;

impl std::fmt::Display for SignedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Steam signed SaveSync out")
    }
}

impl std::error::Error for SignedOut {}

#[derive(Clone)]
struct QrLogin {
    id: u64,
    url: String,
    started: i64,
}

#[derive(Default)]
struct Run {
    checking: bool,
    games: u32,
    error: Option<String>,
}

pub struct Steam {
    ep: Endpoints,
    /// Does not follow redirects: a redirect to the login page means the session ended.
    http: reqwest::Client,
    login: Mutex<Option<QrLogin>>,
    run: Mutex<Run>,
    /// The `Cookie` header of a signed-in store session.
    web: tokio::sync::Mutex<Option<String>>,
    wake: Notify,
}

impl Steam {
    pub fn new(base: Option<&str>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("SaveSync/", env!("CARGO_PKG_VERSION"), " (+https://github.com/savesync-app/savesync)"))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Steam {
            ep: Endpoints::new(base),
            http,
            login: Mutex::new(None),
            run: Mutex::new(Run::default()),
            web: tokio::sync::Mutex::new(None),
            wake: Notify::new(),
        })
    }

    /// Calls `IAuthenticationService/<method>`. Steam puts its result code in `x-eresult`.
    async fn auth_call<T: DeserializeOwned>(&self, method: &str, form: &[(&str, &str)]) -> Result<T> {
        let url = format!("{}/IAuthenticationService/{method}/v1/", self.ep.api);
        let r = self.http.post(url).form(form).send().await?;
        let eresult = r.headers().get("x-eresult").and_then(|v| v.to_str().ok()?.parse::<i32>().ok()).unwrap_or(1);
        if eresult != 1 {
            bail!("Steam answered with code {eresult}");
        }
        #[derive(Deserialize)]
        struct Wrap<T> {
            response: T,
        }
        Ok(r.error_for_status()?.json::<Wrap<T>>().await?.response)
    }

    /// Turns the sign-in token into a store session, as steampowered.com does after a login.
    async fn sign_in_web(&self, token: &str) -> Result<String> {
        let sessionid = crate::auth::random_token(12);
        let redir = format!("{COMMUNITY}/login/home/?goto=");
        let form = reqwest::multipart::Form::new()
            .text("nonce", token.to_string())
            .text("sessionid", sessionid.clone())
            .text("redir", redir.clone());
        let r = self
            .http
            .post(format!("{}/jwt/finalizelogin", self.ep.login))
            .header(ORIGIN, COMMUNITY)
            .header(REFERER, redir)
            .multipart(form)
            .send()
            .await?
            .error_for_status()?;

        #[derive(Deserialize)]
        struct Transfer {
            url: String,
            #[serde(default)]
            params: serde_json::Map<String, serde_json::Value>,
        }
        #[derive(Deserialize)]
        struct Finalize {
            #[serde(rename = "steamID", default)]
            steam_id: Option<String>,
            #[serde(default)]
            transfer_info: Vec<Transfer>,
        }
        let body: Finalize = r.json().await.map_err(|_| SignedOut)?;
        let (Some(steam_id), Some(store)) = (body.steam_id, body.transfer_info.into_iter().find(|t| t.url.starts_with(&self.ep.store)))
        else {
            return Err(SignedOut.into());
        };

        let mut form = reqwest::multipart::Form::new().text("steamID", steam_id);
        for (k, v) in store.params {
            form = form.text(k, v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()));
        }
        let r = self.http.post(&store.url).multipart(form).send().await?;
        let login = r
            .headers()
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok()?.split(';').next()?.trim().strip_prefix("steamLoginSecure="))
            .find(|v| !v.is_empty() && *v != "deleted")
            .map(str::to_string);
        let Some(login) = login else { return Err(SignedOut.into()) };
        // `timezoneOffset` makes the store show times in UTC instead of Pacific time.
        Ok(format!("steamLoginSecure={login}; sessionid={sessionid}; timezoneOffset=0,0; Steam_Language=english"))
    }

    /// A store page with the session, signing in again once when it ran out.
    async fn page(&self, token: &str, url: &str) -> Result<String> {
        let mut web = self.web.lock().await;
        for attempt in 0..2 {
            let cookie = match web.as_ref() {
                Some(c) => c.clone(),
                None => web.insert(self.sign_in_web(token).await?).clone(),
            };
            let r = self.http.get(url).header(COOKIE, cookie).send().await?;
            let status = r.status();
            if status.is_redirection() || status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
                *web = None;
                if attempt == 0 {
                    continue;
                }
                return Err(SignedOut.into());
            }
            return Ok(r.error_for_status()?.text().await?);
        }
        Err(SignedOut.into())
    }
}

// ---- sign-in with the Steam app -----------------------------------------------------------

#[derive(Deserialize)]
struct Begin {
    client_id: String,
    request_id: String,
    challenge_url: String,
    #[serde(default)]
    interval: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Poll {
    new_client_id: Option<String>,
    new_challenge_url: Option<String>,
    refresh_token: Option<String>,
    account_name: Option<String>,
}

/// Shows a QR code for the Steam app. Once it is approved, the server keeps the sign-in.
pub async fn connect(state: &Shared) -> Result<()> {
    let s = &state.steam;
    let begin: Begin = s
        .auth_call("BeginAuthSessionViaQR", &[("device_friendly_name", "SaveSync"), ("platform_type", "2")])
        .await
        .map_err(|e| anyhow!("Steam did not start a sign-in ({e})"))?;
    let id = rand::random::<u64>();
    *s.login.lock().unwrap() = Some(QrLogin { id, url: begin.challenge_url, started: now_ms() });
    s.run.lock().unwrap().error = None;
    let interval = Duration::from_secs_f64(begin.interval.unwrap_or(5.0).clamp(1.0, 10.0));
    tokio::spawn(wait_for_phone(state.clone(), id, begin.client_id, begin.request_id, interval));
    Ok(())
}

pub fn cancel(state: &Shared) {
    *state.steam.login.lock().unwrap() = None;
}

async fn wait_for_phone(state: Shared, id: u64, mut client_id: String, request_id: String, interval: Duration) {
    let s = &state.steam;
    let ours = || s.login.lock().unwrap().as_ref().filter(|l| l.id == id).map(|l| l.started);
    let result = loop {
        tokio::time::sleep(interval).await;
        let Some(started) = ours() else { return };
        if now_ms() - started > QR_TIMEOUT_MS {
            break Err("The QR code ran out. Try again.".to_string());
        }
        match s.auth_call::<Poll>("PollAuthSessionStatus", &[("client_id", &client_id), ("request_id", &request_id)]).await {
            Ok(p) => {
                if let Some(c) = p.new_client_id.filter(|c| !c.is_empty()) {
                    client_id = c;
                }
                if let Some(url) = p.new_challenge_url.filter(|u| !u.is_empty()) {
                    if let Some(l) = s.login.lock().unwrap().as_mut().filter(|l| l.id == id) {
                        l.url = url;
                    }
                }
                if let Some(token) = p.refresh_token.filter(|t| !t.is_empty()) {
                    break Ok((token, p.account_name.unwrap_or_default()));
                }
            }
            Err(e) => {
                tracing::info!("Steam sign-in ended: {e:#}");
                break Err("The sign-in was cancelled or ran out. Try again.".to_string());
            }
        }
    };
    {
        let mut login = s.login.lock().unwrap();
        if login.as_ref().map(|l| l.id) != Some(id) {
            return;
        }
        *login = None;
    }
    match result {
        Ok((token, account)) => {
            let saved = (|| -> Result<()> {
                let conn = state.db();
                db::meta_set(&conn, "steam_token", &token)?;
                db::meta_set(&conn, "steam_account", &account)?;
                db::meta_delete(&conn, "steam_expired")?;
                db::log(&conn, "pair", None, Some(DEVICE.1), &format!("Connected the Steam account {account}"))?;
                Ok(())
            })();
            match saved {
                Ok(()) => {
                    *s.web.lock().await = None;
                    s.run.lock().unwrap().error = None;
                    s.wake.notify_one();
                }
                Err(e) => s.run.lock().unwrap().error = Some(format!("Could not save the sign-in: {e}")),
            }
        }
        Err(msg) => s.run.lock().unwrap().error = Some(msg),
    }
}

/// Forgets the Steam account and what Steam Cloud listed.
pub async fn disconnect(state: &Shared) -> Result<()> {
    cancel(state);
    *state.steam.web.lock().await = None;
    *state.steam.run.lock().unwrap() = Run::default();
    let conn = state.db();
    let had = db::meta_get(&conn, "steam_token")?.is_some();
    for key in ["steam_token", "steam_account", "steam_expired", "steam_last_check"] {
        db::meta_delete(&conn, key)?;
    }
    db::steam_seen_clear(&conn)?;
    if had {
        db::log(&conn, "pair", None, Some(DEVICE.1), "Disconnected Steam")?;
    }
    Ok(())
}

pub fn check_now(state: &Shared) {
    state.steam.run.lock().unwrap().checking = true;
    state.steam.wake.notify_one();
}

pub fn status(state: &Shared) -> SteamStatus {
    let s = &state.steam;
    let (token, account, expired, last_check) = {
        let conn = state.db();
        let get = |k: &str| db::meta_get(&conn, k).ok().flatten();
        (get("steam_token"), get("steam_account"), get("steam_expired").is_some(), get("steam_last_check"))
    };
    let login = s.login.lock().unwrap().clone();
    let run = s.run.lock().unwrap();
    let state = match (&login, &token) {
        (Some(_), _) => "waiting",
        (None, None) => "off",
        (None, Some(_)) if expired => "expired",
        _ => "connected",
    };
    SteamStatus {
        state: state.into(),
        account: account.filter(|_| token.is_some()),
        qr_svg: login.and_then(|l| qr_svg(&l.url)),
        checking: run.checking,
        last_check: last_check.and_then(|v| v.parse().ok()),
        games: run.games,
        error: run.error.clone(),
    }
}

fn qr_svg(url: &str) -> Option<String> {
    use qrcode::render::svg;
    let code = qrcode::QrCode::new(url.as_bytes()).ok()?;
    Some(
        code.render::<svg::Color>()
            .min_dimensions(220, 220)
            .quiet_zone(true)
            .dark_color(svg::Color("#000000"))
            .light_color(svg::Color("#ffffff"))
            .build(),
    )
}

// ---- the check ----------------------------------------------------------------------------

/// Checks Steam Cloud every 10 minutes and whenever someone presses **Check now**.
pub async fn run(state: Shared) {
    tokio::time::sleep(Duration::from_secs(5)).await;
    loop {
        let signed_in = {
            let conn = state.db();
            db::meta_get(&conn, "steam_token").ok().flatten().is_some() && db::meta_get(&conn, "steam_expired").ok().flatten().is_none()
        };
        if signed_in {
            state.steam.run.lock().unwrap().checking = true;
            let result = check(&state).await;
            let conn = state.db();
            let _ = db::meta_set(&conn, "steam_last_check", &now_ms().to_string());
            let mut run = state.steam.run.lock().unwrap();
            run.checking = false;
            run.error = None;
            match result {
                Ok(()) => {}
                Err(e) if e.is::<SignedOut>() => {
                    tracing::warn!("Steam Cloud: Steam no longer accepts the sign-in");
                    let _ = db::meta_set(&conn, "steam_expired", "1");
                    let _ = db::log(&conn, "error", None, Some(DEVICE.1), "Steam signed SaveSync out. Connect Steam again in Settings.");
                }
                Err(e) => {
                    tracing::warn!("Steam Cloud check failed: {e:#}");
                    run.error = Some(format!("{e:#}"));
                }
            }
        } else {
            state.steam.run.lock().unwrap().checking = false;
        }
        tokio::select! {
            _ = tokio::time::sleep(CHECK_EVERY) => {}
            _ = state.steam.wake.notified() => {}
        }
    }
}

fn steam_appid(g: &Game) -> Option<u32> {
    g.steam_appid.or_else(|| g.keys.iter().find_map(|k| k.strip_prefix("steam:")?.parse().ok()))
}

async fn check(state: &Shared) -> Result<()> {
    let s = &state.steam;
    let Some(token) = db::meta_get(&state.db(), "steam_token")? else { return Ok(()) };
    let index = s.page(&token, &format!("{}/account/remotestorage/?l=english", s.ep.store)).await?;
    let in_cloud: HashSet<u32> = parse_index(&index).into_iter().collect();
    let games = db::games(&state.db())?;
    let mut todo: Vec<(String, String, u32)> = Vec::new();
    for g in &games {
        if let Some(appid) = steam_appid(g).filter(|a| in_cloud.contains(a)) {
            if !todo.iter().any(|t| t.2 == appid) {
                todo.push((g.id.clone(), g.title.clone(), appid));
            }
        }
    }
    s.run.lock().unwrap().games = todo.len() as u32;

    let mut failed = Vec::new();
    for (id, title, appid) in todo {
        if let Err(e) = check_game(state, &token, &id, appid).await {
            if e.is::<SignedOut>() {
                return Err(e);
            }
            tracing::warn!("Steam Cloud: {title}: {e:#}");
            failed.push(title);
        }
    }
    if !failed.is_empty() {
        bail!("Could not check {}", failed.join(", "));
    }
    Ok(())
}

async fn check_game(state: &Shared, token: &str, game_id: &str, appid: u32) -> Result<()> {
    let s = &state.steam;
    let now = now_ms();

    // The files, page by page.
    let mut listed = Vec::new();
    let mut url = format!("{}/account/remotestorageapp/?appid={appid}&l=english", s.ep.store);
    for _ in 0..40 {
        let html = s.page(token, &url).await?;
        listed.extend(parse_app(&html, now));
        match next_page(&html).filter(|n| n.starts_with(&s.ep.store)) {
            Some(n) if n.contains("l=english") => url = n,
            Some(n) => url = format!("{n}&l=english"),
            None => break,
        }
    }

    // Canonical paths. Where only the case differs from the head, take the head's spelling.
    let head_files = head_files(state, game_id)?;
    let spelled: HashMap<String, &str> = head_files.iter().map(|f| (f.path.to_lowercase(), f.path.as_str())).collect();
    let mut cloud: Vec<(Listed, String)> = Vec::new();
    for f in listed {
        let Some(path) = canonical(&f.root, &f.path) else {
            tracing::warn!("Steam Cloud: app {appid}: unknown root {:?} for {}", f.root, f.path);
            continue;
        };
        let path = spelled.get(&path.to_lowercase()).map(|p| p.to_string()).unwrap_or(path);
        if !cloud.iter().any(|(_, p)| *p == path) {
            cloud.push((f, path));
        }
    }

    // What changed since the last check.
    let seen = db::steam_seen(&state.db(), appid)?;
    let first = seen.is_empty();
    let gone = seen.keys().any(|p| !cloud.iter().any(|(_, c)| c == p));
    let missing: HashSet<String> = {
        let hashes: Vec<String> = seen.values().map(|v| v.hash.clone()).collect();
        db::blobs_missing(&state.db(), &hashes)?.into_iter().collect()
    };
    let mut entries = Vec::new();
    let mut rows = Vec::new();
    let mut fetched = 0;
    for (f, path) in &cloud {
        let known = seen.get(path).filter(|v| v.time == f.time && v.listed_size == f.size && !missing.contains(&v.hash));
        let (hash, size) = match known {
            Some(v) => (v.hash.clone(), v.size),
            None => {
                fetched += 1;
                download(state, f).await?
            }
        };
        entries.push(FileEntry { path: path.clone(), size, hash: hash.clone(), mtime: f.time });
        rows.push((path.clone(), SteamSeen { time: f.time, listed_size: f.size, hash, size }));
    }
    if !first && fetched == 0 && !gone {
        return Ok(());
    }

    // Decide, and keep the result. One lock, so no device moves the head in between.
    let changed = {
        let mut conn = state.db();
        let head = db::game_head(&conn, game_id)?.ok_or_else(|| anyhow!("the game is gone"))?;
        let head_files = match &head {
            Some(h) => db::snapshot(&conn, game_id, h)?.map(|d| d.files).unwrap_or_default(),
            None => Vec::new(),
        };
        let seen_hashes: HashMap<String, String> = seen.into_iter().map(|(p, v)| (p, v.hash)).collect();
        let changed = match plan(&head_files, &entries, &seen_hashes) {
            Plan::Same => false,
            Plan::Newer(files) => {
                let label = "Newer save from Steam Cloud";
                let id = db::snapshot_insert(&conn, game_id, head.as_deref(), Some(DEVICE), None, SnapshotKind::Auto, Some(label), &files)?;
                db::game_set_head(&conn, game_id, &id)?;
                db::log(&conn, "upload", Some(game_id), Some(DEVICE.1), "Took a newer save from Steam Cloud")?;
                true
            }
            // A device has a newer save. On the first check that is all; later it was a real
            // conflict, so the Steam Cloud save is kept in the history.
            Plan::Older(_) if first => false,
            Plan::Older(files) => {
                let label = "Conflict: older save from Steam Cloud (kept for safety)";
                db::snapshot_insert(&conn, game_id, head.as_deref(), Some(DEVICE), None, SnapshotKind::Conflict, Some(label), &files)?;
                db::log(&conn, "conflict", Some(game_id), Some(DEVICE.1), "Kept an older save from Steam Cloud, a device had a newer one")?;
                true
            }
        };
        db::steam_seen_set(&mut conn, appid, &rows)?;
        changed
    };
    if changed {
        let _ = state.changed_tx.send(game_id.to_string());
    }
    Ok(())
}

fn head_files(state: &Shared, game_id: &str) -> Result<Vec<FileEntry>> {
    let conn = state.db();
    Ok(match db::game_head(&conn, game_id)?.flatten() {
        Some(h) => db::snapshot(&conn, game_id, &h)?.map(|d| d.files).unwrap_or_default(),
        None => Vec::new(),
    })
}

/// Downloads one file into the blob store. Returns its hash and size.
async fn download(state: &Shared, f: &Listed) -> Result<(String, u64)> {
    if !(f.url.starts_with("https://") || f.url.starts_with("http://")) {
        bail!("{}: no download link", f.path);
    }
    if f.size > MAX_FILE {
        bail!("{} is too big ({} MB)", f.path, f.size >> 20);
    }
    let r = state.http.get(&f.url).send().await?.error_for_status()?;
    if r.content_length().is_some_and(|l| l > MAX_FILE) {
        bail!("{} is too big", f.path);
    }
    let data = r.bytes().await?;
    let hash = blake3::hash(&data).to_hex().to_string();
    let size = data.len() as u64;
    let (s2, h) = (state.clone(), hash.clone());
    let stored = tokio::task::spawn_blocking(move || s2.blobs.put(&h, &data)).await??;
    db::blob_insert(&state.db(), &hash, size, stored)?;
    Ok((hash, size))
}

// ---- deciding -----------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Plan {
    /// The head already has what Steam Cloud has.
    Same,
    /// Steam Cloud is newer: these files become the new checkpoint.
    Newer(Vec<FileEntry>),
    /// A device saved later than Steam Cloud. These files would be the Steam Cloud version.
    Older(Vec<FileEntry>),
}

/// Compares what Steam Cloud has (`cloud`) with the current checkpoint (`head`). `seen` holds the
/// hashes Steam Cloud listed at the last check, empty on the first one.
///
/// Steam Cloud wins when only it changed since the last check, or when its newest file is newer
/// than the head's files it would replace. Its times are to the minute, so a minute counts as a tie,
/// and a tie goes to Steam Cloud. Files of other sources in the head stay as they are.
pub fn plan(head: &[FileEntry], cloud: &[FileEntry], seen: &HashMap<String, String>) -> Plan {
    let by_path: HashMap<&str, &FileEntry> = head.iter().map(|f| (f.path.as_str(), f)).collect();
    let listed: HashSet<&str> = cloud.iter().map(|f| f.path.as_str()).collect();
    // Files Steam Cloud deleted since the last check.
    let gone: Vec<&str> = seen.keys().map(String::as_str).filter(|p| !listed.contains(p) && by_path.contains_key(p)).collect();
    let changed: Vec<&FileEntry> = cloud.iter().filter(|c| by_path.get(c.path.as_str()).is_none_or(|h| h.hash != c.hash)).collect();
    if changed.is_empty() && gone.is_empty() {
        return Plan::Same;
    }

    let mut files: Vec<FileEntry> =
        head.iter().filter(|f| !listed.contains(f.path.as_str()) && !gone.contains(&f.path.as_str())).cloned().collect();
    files.extend(cloud.iter().cloned());
    files.sort_by(|a, b| a.path.cmp(&b.path));

    // Head files this would replace or remove.
    let touched: Vec<&FileEntry> =
        changed.iter().map(|c| c.path.as_str()).chain(gone.iter().copied()).filter_map(|p| by_path.get(p).copied()).collect();
    let only_cloud_moved = !seen.is_empty() && touched.iter().all(|h| seen.get(&h.path) == Some(&h.hash));
    let cloud_newest = changed.iter().map(|c| c.mtime).max().unwrap_or(i64::MIN);
    let head_newest = touched.iter().map(|h| h.mtime).max();
    let newer = only_cloud_moved || head_newest.is_none_or(|h| cloud_newest.saturating_add(60_000) > h);
    if newer {
        Plan::Newer(files)
    } else {
        Plan::Older(files)
    }
}

// ---- reading the Steam pages ----------------------------------------------------------------

/// One file on a Steam Cloud page.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    /// Steam's name for the folder, e.g. `WinAppDataRoaming`. Empty or `Default` is the app's
    /// own Steam Cloud folder.
    pub root: String,
    pub path: String,
    /// As the page shows it, so only roughly.
    pub size: u64,
    /// Unix milliseconds, to the minute.
    pub time: i64,
    pub url: String,
}

/// The app ids on `account/remotestorage`.
pub fn parse_index(html: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for row in table_rows(html) {
        let appid = row.iter().filter_map(|c| c.1.as_deref()).find_map(|href| {
            let rest = &href[href.find("appid=")? + 6..];
            rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok()
        });
        if let Some(a) = appid.filter(|a| !out.contains(a)) {
            out.push(a);
        }
    }
    out
}

/// The files on one `account/remotestorageapp` page: root, file, size, date, download link.
pub fn parse_app(html: &str, now: i64) -> Vec<Listed> {
    let mut out = Vec::new();
    for row in table_rows(html) {
        if row.len() < 5 {
            continue;
        }
        let (Some(time), Some(url)) = (parse_time(&row[3].0, now), row[4].1.clone()) else {
            tracing::debug!("Steam Cloud: skipped a row: {row:?}");
            continue;
        };
        out.push(Listed { root: row[0].0.clone(), path: row[1].0.clone(), size: parse_size(&row[2].0), time, url });
    }
    out
}

/// The link of a `next >>` button, if there is one.
pub fn next_page(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(i) = lower[pos..].find("<a ") {
        let start = pos + i;
        let end = lower[start..].find("</a>").map_or(lower.len(), |e| start + e);
        let tag = &html[start..end];
        if text(tag).to_lowercase().starts_with("next") {
            if let Some(href) = first_href(tag).filter(|h| h.contains("index=")) {
                return Some(href);
            }
        }
        pos = end.max(start + 3);
    }
    None
}

/// The rows of the first table body, each cell as its text and its first link.
fn table_rows(html: &str) -> Vec<Vec<(String, Option<String>)>> {
    // ASCII lowercase keeps every byte offset, so positions in `lower` work in `html`.
    let lower = html.to_ascii_lowercase();
    let Some(start) = lower.find("<tbody") else { return Vec::new() };
    let end = lower[start..].find("</tbody>").map_or(lower.len(), |e| start + e);
    let mut rows = Vec::new();
    let mut pos = start;
    while let Some(i) = lower[pos..end].find("<tr") {
        let row_start = pos + i;
        let row_end = lower[row_start..end].find("</tr>").map_or(end, |e| row_start + e);
        let mut cells = Vec::new();
        let mut cur = row_start;
        while let Some(j) = lower[cur..row_end].find("<td") {
            let cell = cur + j;
            let Some(open) = lower[cell..row_end].find('>').map(|o| cell + o + 1) else { break };
            let close = lower[open..row_end].find("</td>").map_or(row_end, |c| open + c);
            let inner = &html[open..close];
            cells.push((text(inner), first_href(inner)));
            cur = close;
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
        pos = row_end.max(row_start + 3);
    }
    rows
}

/// Text without tags, entities decoded, spaces collapsed.
fn text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_href(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let i = lower.find("href=")? + 5;
    let quote = html[i..].chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let rest = &html[i + 1..];
    let href = &rest[..rest.find(quote)?];
    Some(decode(href).trim().to_string())
}

fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest[..rest.len().min(10)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// "6.69 MB" → bytes.
fn parse_size(s: &str) -> u64 {
    let mut parts = s.split_whitespace();
    let n: f64 = parts.next().and_then(|n| n.replace(',', "").parse().ok()).unwrap_or(0.0);
    let unit = parts.next().unwrap_or("B").to_ascii_uppercase();
    let factor = match unit.chars().next() {
        Some('K') => 1024.0,
        Some('M') => 1024.0 * 1024.0,
        Some('G') => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (n * factor).round() as u64
}

/// "6 Apr @ 1:06pm", "Apr 6, 2020 @ 11:49pm", … in UTC (see `timezoneOffset`). Without a year
/// it is the current one, unless that would be in the future.
pub fn parse_time(s: &str, now: i64) -> Option<i64> {
    use chrono::{Datelike, NaiveDate};
    let (date, time) = s.split_once('@')?;
    let date = date.replace(',', " ");
    let tokens: Vec<&str> = date.split_whitespace().collect();
    let day_first = tokens.first()?.chars().all(|c| c.is_ascii_digit());
    let (day, month, year) = match (tokens.as_slice(), day_first) {
        ([d, m], true) | ([m, d], false) => (*d, *m, None),
        ([d, m, y], true) | ([m, d, y], false) => (*d, *m, Some(*y)),
        _ => return None,
    };
    let day: u32 = day.parse().ok()?;
    let month = month_number(month)?;
    let time = time.trim().to_ascii_lowercase();
    let pm = time.ends_with("pm");
    let am = time.ends_with("am");
    let (h, m) = time.trim_end_matches("am").trim_end_matches("pm").trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    let h = match (am, pm, h) {
        (true, _, 12) => 0,
        (_, true, 12) => 12,
        (_, true, h) => h + 12,
        (_, _, h) => h,
    };
    let at = |y: i32| Some(NaiveDate::from_ymd_opt(y, month, day)?.and_hms_opt(h, m, 0)?.and_utc().timestamp_millis());
    match year {
        Some(y) => at(y.parse().ok()?),
        None => {
            let this_year = chrono::DateTime::from_timestamp_millis(now)?.year();
            match at(this_year) {
                Some(t) if t <= now + 24 * 3600 * 1000 => Some(t),
                _ => at(this_year - 1),
            }
        }
    }
}

fn month_number(m: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let m = m.get(..3)?.to_ascii_lowercase();
    MONTHS.iter().position(|x| *x == m).map(|i| i as u32 + 1)
}

/// Steam's folder names → SaveSync's canonical paths, so a file from Steam Cloud gets the path a
/// device would give it.
pub fn canonical(root: &str, path: &str) -> Option<String> {
    let key: String = root.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    let base = match key.as_str() {
        "" | "default" => "<steamRemote>",
        "gameinstall" | "appinstalldirectory" => "<base>",
        "winmydocuments" => "<winDocuments>",
        "winappdatalocal" => "<winLocalAppData>",
        "winappdatalocallow" => "<winLocalAppDataLow>",
        "winappdataroaming" => "<winAppData>",
        "winsavedgames" => "<home>/Saved Games",
        "winprogramdata" => "<winProgramData>",
        "machome" | "linuxhome" => "<home>",
        "macappsupport" => "<home>/Library/Application Support",
        "macdocuments" => "<home>/Documents",
        "maccaches" => "<home>/Library/Caches",
        "linuxxdgdatahome" => "<xdgData>",
        "linuxxdgconfighome" => "<xdgConfig>",
        _ => return None,
    };
    let mut parts = Vec::new();
    for part in path.trim().split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.chars().any(char::is_control) => return None,
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("{base}/{}", parts.join("/")))
}

#[cfg(test)]
mod tests;
