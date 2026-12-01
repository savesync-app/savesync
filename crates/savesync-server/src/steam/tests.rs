use super::*;
use crate::state::{AppState, ServerConfig};
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use savesync_core::model::GameIdentity;
use std::sync::Arc;

const MIN: i64 = 60_000;

fn file(path: &str, hash: &str, mtime: i64) -> FileEntry {
    FileEntry { path: path.into(), size: 1, hash: hash.into(), mtime }
}

fn seen(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(p, h)| (p.to_string(), h.to_string())).collect()
}

fn paths(p: &Plan) -> Vec<(String, String)> {
    match p {
        Plan::Newer(f) | Plan::Older(f) => f.iter().map(|f| (f.path.clone(), f.hash.clone())).collect(),
        Plan::Same => Vec::new(),
    }
}

// ---- reading the pages ------------------------------------------------------------------------

#[test]
fn times_are_read_in_utc() {
    let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap().and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp_millis();
    let at = |y, mo, d, h, mi| chrono::NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, 0).unwrap().and_utc().timestamp_millis();
    assert_eq!(parse_time("6 Apr @ 1:06pm", now), Some(at(2026, 4, 6, 13, 6)));
    assert_eq!(parse_time("Apr 6 @ 1:06am", now), Some(at(2026, 4, 6, 1, 6)));
    assert_eq!(parse_time("6 Aug, 2020 @ 11:49pm", now), Some(at(2020, 8, 6, 23, 49)));
    assert_eq!(parse_time("Aug 6, 2020 @ 12:05am", now), Some(at(2020, 8, 6, 0, 5)));
    assert_eq!(parse_time("1 Dec @ 12:30pm", now), Some(at(2026, 12, 1, 12, 30)));
    // A date later this year without a year is last year's.
    assert_eq!(parse_time("24 Dec @ 9:00am", now), Some(at(2025, 12, 24, 9, 0)));
    assert_eq!(parse_time("yesterday", now), None);
}

#[test]
fn sizes_are_read() {
    assert_eq!(parse_size("123 B"), 123);
    assert_eq!(parse_size("4.75 KB"), 4864);
    assert_eq!(parse_size("6.69 MB"), 7_014_973);
    assert_eq!(parse_size("1,024 bytes"), 1024);
}

const INDEX: &str = r#"<html><body><div id="main_content"><table class="accountTable">
<thead><tr><th>Game</th><th>Files</th><th>Size</th><th></th></tr></thead>
<tbody>
<tr><td> Hades </td><td> 2 </td><td> 4.75 KB </td>
<td><a href="https://store.steampowered.com/account/remotestorageapp/?appid=1145360">Show Files</a></td></tr>
<tr><td> Half-Life &amp; Friends </td><td> 1 </td><td> 12 B </td>
<td><a href='https://store.steampowered.com/account/remotestorageapp/?appid=70&amp;l=english'>Show Files</a></td></tr>
</tbody></table></div></body></html>"#;

const APP: &str = r#"<div id="main_content"><table class="accountTable">
<thead><tr><th>Root</th><th>File</th><th>Size</th><th>Date</th><th></th></tr></thead>
<tbody>
<tr>
  <td> WinSavedGames </td>
  <td> kingdomcome/saves/playline0/autosave2465.whs </td>
  <td> 6.69 MB </td>
  <td> 6 Aug, 2020 @ 11:49pm</td>
  <td> <a href="https://cdn.steamusercontent.com/filedownload/abc?x=1&amp;y=2">Download</a> </td>
</tr>
<tr><td></td><td>Profile1.sav</td><td>4.75 KB</td><td>6 Aug, 2020 @ 1:06pm</td><td><a href="https://cdn.steamusercontent.com/filedownload/def">Download</a></td></tr>
</tbody></table>
<div class="pagination"><a href="https://store.steampowered.com/account/remotestorageapp?appid=379430&amp;index=50">next &gt;&gt;</a></div>
</div>"#;

#[test]
fn the_index_lists_app_ids() {
    assert_eq!(parse_index(INDEX), vec![1145360, 70]);
    assert!(parse_index("<html>Sign in</html>").is_empty());
}

#[test]
fn an_app_page_lists_files_and_the_next_page() {
    let files = parse_app(APP, 0);
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].root, "WinSavedGames");
    assert_eq!(files[0].path, "kingdomcome/saves/playline0/autosave2465.whs");
    assert_eq!(files[0].url, "https://cdn.steamusercontent.com/filedownload/abc?x=1&y=2");
    assert_eq!(files[1].root, "");
    assert_eq!(files[1].size, 4864);
    assert_eq!(next_page(APP).as_deref(), Some("https://store.steampowered.com/account/remotestorageapp?appid=379430&index=50"));
    assert_eq!(next_page(INDEX), None);
}

#[test]
fn steam_folders_become_canonical_paths() {
    assert_eq!(canonical("", "Profile1.sav").as_deref(), Some("<steamRemote>/Profile1.sav"));
    assert_eq!(canonical("WinAppDataRoaming", "Hades\\Save.sav").as_deref(), Some("<winAppData>/Hades/Save.sav"));
    assert_eq!(canonical("WinSavedGames", "kc/a.whs").as_deref(), Some("<home>/Saved Games/kc/a.whs"));
    assert_eq!(canonical("WinAppDataLocalLow", "a/b").as_deref(), Some("<winLocalAppDataLow>/a/b"));
    assert_eq!(canonical("GameInstall", "./saves/1").as_deref(), Some("<base>/saves/1"));
    assert_eq!(canonical("LinuxXdgDataHome", "game/s").as_deref(), Some("<xdgData>/game/s"));
    assert_eq!(canonical("WinAppDataRoaming", "../etc/passwd"), None);
    assert_eq!(canonical("SomethingNew", "a"), None);
}

// ---- deciding -------------------------------------------------------------------------------

#[test]
fn a_newer_cloud_save_wins_on_the_first_check() {
    let head = [file("<steamRemote>/a", "old", 10 * MIN), file("<winAppData>/Mod/x", "mod", 5 * MIN)];
    let cloud = [file("<steamRemote>/a", "new", 20 * MIN), file("<steamRemote>/b", "added", 20 * MIN)];
    let p = plan(&head, &cloud, &HashMap::new());
    assert!(matches!(p, Plan::Newer(_)));
    assert_eq!(
        paths(&p),
        [("<steamRemote>/a", "new"), ("<steamRemote>/b", "added"), ("<winAppData>/Mod/x", "mod")].map(|(a, b)| (a.into(), b.into()))
    );
}

#[test]
fn an_older_cloud_save_loses() {
    let head = [file("<steamRemote>/a", "mine", 30 * MIN)];
    let cloud = [file("<steamRemote>/a", "cloud", 20 * MIN)];
    assert!(matches!(plan(&head, &cloud, &HashMap::new()), Plan::Older(_)));
}

#[test]
fn the_same_minute_goes_to_steam_cloud() {
    // Steam shows times to the minute: 12:20 can be 12:20:59.
    let head = [file("<steamRemote>/a", "mine", 20 * MIN + 30_000)];
    let cloud = [file("<steamRemote>/a", "cloud", 20 * MIN)];
    assert!(matches!(plan(&head, &cloud, &HashMap::new()), Plan::Newer(_)));
}

#[test]
fn equal_files_change_nothing() {
    let head = [file("<steamRemote>/a", "h", 30 * MIN)];
    let cloud = [file("<steamRemote>/a", "h", 10 * MIN)];
    assert_eq!(plan(&head, &cloud, &seen(&[("<steamRemote>/a", "h")])), Plan::Same);
}

#[test]
fn when_only_steam_cloud_moved_it_wins_whatever_the_time() {
    // The head still holds what Steam Cloud had last time, so the new cloud file is newer, even
    // when a clock is off.
    let head = [file("<steamRemote>/a", "v1", 30 * MIN)];
    let cloud = [file("<steamRemote>/a", "v2", 10 * MIN)];
    assert!(matches!(plan(&head, &cloud, &seen(&[("<steamRemote>/a", "v1")])), Plan::Newer(_)));
}

#[test]
fn when_both_moved_the_newer_one_wins() {
    let s = seen(&[("<steamRemote>/a", "v1")]);
    let cloud = [file("<steamRemote>/a", "cloud", 20 * MIN)];
    assert!(matches!(plan(&[file("<steamRemote>/a", "device", 40 * MIN)], &cloud, &s), Plan::Older(_)));
    assert!(matches!(plan(&[file("<steamRemote>/a", "device", 10 * MIN)], &cloud, &s), Plan::Newer(_)));
}

#[test]
fn a_file_deleted_in_steam_cloud_goes() {
    let head = [file("<steamRemote>/a", "a", 10 * MIN), file("<steamRemote>/old", "o", 10 * MIN)];
    let cloud = [file("<steamRemote>/a", "a", 10 * MIN)];
    let p = plan(&head, &cloud, &seen(&[("<steamRemote>/a", "a"), ("<steamRemote>/old", "o")]));
    assert_eq!(paths(&p), vec![("<steamRemote>/a".to_string(), "a".to_string())]);
    assert!(matches!(p, Plan::Newer(_)));
}

// ---- end to end, against a fake Steam -----------------------------------------------------------

#[derive(Default)]
struct Fake {
    base: String,
    polls: u32,
    signed_out: bool,
    /// root, path, date as Steam shows it, content.
    files: Vec<(&'static str, &'static str, &'static str, Vec<u8>)>,
}

type FakeState = Arc<std::sync::Mutex<Fake>>;

fn qr_ok(body: serde_json::Value) -> Response {
    ([("x-eresult", "1")], Json(serde_json::json!({ "response": body }))).into_response()
}

async fn fake_steam(fake: FakeState) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    fake.lock().unwrap().base = base.clone();
    let app = Router::new()
        .route(
            "/api/IAuthenticationService/BeginAuthSessionViaQR/v1/",
            post(|| async {
                qr_ok(serde_json::json!({ "client_id": "77", "request_id": "cmVx", "challenge_url": "https://s.team/q/1/77", "interval": 1 }))
            }),
        )
        .route(
            "/api/IAuthenticationService/PollAuthSessionStatus/v1/",
            post(|State(f): State<FakeState>, body: String| async move {
                assert!(body.contains("client_id=77") && body.contains("request_id=cmVx"), "{body}");
                let mut f = f.lock().unwrap();
                f.polls += 1;
                if f.polls < 2 {
                    qr_ok(serde_json::json!({ "had_remote_interaction": false }))
                } else {
                    qr_ok(serde_json::json!({ "refresh_token": "REFRESH", "account_name": "gamer" }))
                }
            }),
        )
        .route(
            "/login/jwt/finalizelogin",
            post(|State(f): State<FakeState>, body: String| async move {
                let f = f.lock().unwrap();
                if f.signed_out || !body.contains("REFRESH") {
                    return Json(serde_json::json!({ "error": 8 }));
                }
                let base = &f.base;
                Json(serde_json::json!({
                    "steamID": "76561190000000000",
                    "transfer_info": [
                        { "url": format!("{base}/community/login/settoken"), "params": { "nonce": "n1", "auth": "a1" } },
                        { "url": format!("{base}/store/login/settoken"), "params": { "nonce": "n2", "auth": "a2" } },
                    ],
                }))
            }),
        )
        .route(
            "/store/login/settoken",
            post(|body: String| async move {
                assert!(body.contains("n2") && body.contains("76561190000000000"), "{body}");
                ([(header::SET_COOKIE, "steamLoginSecure=7656%7C%7Cjwt; Path=/; Secure; HttpOnly")], "").into_response()
            }),
        )
        .route(
            "/store/account/remotestorage/",
            get(|State(f): State<FakeState>, h: HeaderMap| async move {
                if !signed_in(&f, &h) {
                    return (StatusCode::FOUND, [(header::LOCATION, "/login")]).into_response();
                }
                let base = f.lock().unwrap().base.clone();
                format!(
                    "<table><tbody><tr><td>Hades</td><td>2</td><td>1 KB</td><td><a href=\"{base}/store/account/remotestorageapp/?appid=1145360\">Show Files</a></td></tr>\
                     <tr><td>Not on the server</td><td>1</td><td>1 KB</td><td><a href=\"{base}/store/account/remotestorageapp/?appid=999\">Show Files</a></td></tr></tbody></table>"
                )
                .into_response()
            }),
        )
        .route(
            "/store/account/remotestorageapp/",
            get(|State(f): State<FakeState>, h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                if !signed_in(&f, &h) {
                    return (StatusCode::FOUND, [(header::LOCATION, "/login")]).into_response();
                }
                assert_eq!(q.get("appid").map(String::as_str), Some("1145360"));
                assert_eq!(q.get("l").map(String::as_str), Some("english"));
                // One file per page, to follow the "next" link.
                let f = f.lock().unwrap();
                let index: usize = q.get("index").and_then(|i| i.parse().ok()).unwrap_or(0);
                let mut html = String::from("<table><tbody>");
                if let Some((root, path, date, data)) = f.files.get(index) {
                    html += &format!(
                        "<tr><td>{root}</td><td>{path}</td><td>{} B</td><td>{date}</td><td><a href=\"{}/cdn/{index}\">Download</a></td></tr>",
                        data.len(),
                        f.base
                    );
                }
                html += "</tbody></table>";
                if index + 1 < f.files.len() {
                    html += &format!("<a href=\"{}/store/account/remotestorageapp/?appid=1145360&amp;index={}\">next &gt;&gt;</a>", f.base, index + 1);
                }
                html.into_response()
            }),
        )
        .route(
            "/cdn/{i}",
            get(|State(f): State<FakeState>, axum::extract::Path(i): axum::extract::Path<usize>| async move {
                f.lock().unwrap().files[i].3.clone()
            }),
        )
        .with_state(fake);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

fn signed_in(f: &FakeState, h: &HeaderMap) -> bool {
    let cookie = h.get(header::COOKIE).and_then(|v| v.to_str().ok()).unwrap_or("");
    !f.lock().unwrap().signed_out && cookie.contains("steamLoginSecure=7656%7C%7Cjwt") && cookie.contains("timezoneOffset=0,0")
}

fn server(base: &str) -> Shared {
    let dir = std::env::temp_dir().join(format!("savesync-steam-test-{}", rand::random::<u64>()));
    let mut cfg = ServerConfig::from_env();
    cfg.data = dir;
    cfg.metadata = false;
    cfg.steam_base = Some(base.to_string());
    AppState::new(cfg).unwrap().0
}

fn head(state: &Shared, game: &str) -> savesync_core::model::SnapshotDetail {
    let conn = state.db();
    let h = db::game_head(&conn, game).unwrap().flatten().unwrap();
    db::snapshot(&conn, game, &h).unwrap().unwrap()
}

fn hash(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

#[tokio::test]
async fn steam_cloud_saves_come_in_as_checkpoints() {
    let fake: FakeState = Arc::default();
    let base = fake_steam(fake.clone()).await;
    let state = server(&base);

    // Hades on the server, last saved by a PC in 2019, plus a file of another source.
    let game = {
        let conn = state.db();
        let ident = GameIdentity { keys: vec!["steam:1145360".into()], title: "Hades".into(), system: "pc".into(), steam_appid: Some(1145360), title_is_guess: false };
        let id = db::game_create(&conn, &ident).unwrap();
        let old = chrono::NaiveDate::from_ymd_opt(2019, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp_millis();
        let files = [file("<steamRemote>/Profile1.sav", &hash(b"2019"), old), file("<winAppData>/Mod/cfg", &hash(b"mod"), old)];
        let snap = db::snapshot_insert(&conn, &id, None, Some(("pc", "Gaming PC")), None, SnapshotKind::Auto, None, &files).unwrap();
        db::game_set_head(&conn, &id, &snap).unwrap();
        id
    };
    fake.lock().unwrap().files = vec![
        ("", "Profile1.sav", "6 Aug, 2020 @ 11:49pm", b"played on GeForce Now".to_vec()),
        ("WinAppDataRoaming", "Hades/Profile1.sav", "6 Aug, 2020 @ 11:49pm", b"auto cloud".to_vec()),
    ];

    // Sign in with the QR code.
    connect(&state).await.unwrap();
    let st = status(&state);
    assert_eq!(st.state, "waiting");
    assert!(st.qr_svg.as_deref().is_some_and(|s| s.starts_with("<?xml") && s.contains("<svg")));
    for _ in 0..50 {
        if status(&state).state != "waiting" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let st = status(&state);
    assert_eq!((st.state.as_str(), st.account.as_deref()), ("connected", Some("gamer")));
    let json = serde_json::to_string(&st).unwrap();
    assert!(!json.contains("REFRESH"), "the sign-in token never leaves the server");

    // The first check takes the newer save from Steam Cloud and keeps the other source's file.
    check(&state).await.unwrap();
    assert_eq!(status(&state).games, 1);
    let h = head(&state, &game);
    assert_eq!(h.snapshot.device_name.as_deref(), Some("Steam Cloud"));
    assert_eq!(h.snapshot.label.as_deref(), Some("Newer save from Steam Cloud"));
    let got: Vec<(&str, &str)> = h.files.iter().map(|f| (f.path.as_str(), f.hash.as_str())).collect();
    let (a, b, c) = (hash(b"played on GeForce Now"), hash(b"auto cloud"), hash(b"mod"));
    assert_eq!(got, vec![("<steamRemote>/Profile1.sav", a.as_str()), ("<winAppData>/Hades/Profile1.sav", b.as_str()), ("<winAppData>/Mod/cfg", c.as_str())]);
    assert_eq!(state.blobs.get(&a).unwrap(), b"played on GeForce Now");
    assert_eq!(h.files[0].size, 21);

    // Nothing new: no new checkpoint.
    let count = db::snapshots(&state.db(), &game).unwrap().len();
    check(&state).await.unwrap();
    assert_eq!(db::snapshots(&state.db(), &game).unwrap().len(), count);

    // A device saves later than Steam Cloud, then Steam Cloud changes with an older time: the
    // device's save stays current and Steam Cloud's is kept in the history.
    {
        let current = head(&state, &game);
        let (parent, mut files) = (current.snapshot.id, current.files);
        files[0].hash = hash(b"device");
        files[0].mtime = now_ms();
        let conn = state.db();
        let snap = db::snapshot_insert(&conn, &game, Some(&parent), Some(("pc", "Gaming PC")), None, SnapshotKind::Auto, None, &files).unwrap();
        db::game_set_head(&conn, &game, &snap).unwrap();
    }
    fake.lock().unwrap().files[0] = ("", "Profile1.sav", "7 Aug, 2020 @ 9:00am", b"older cloud".to_vec());
    check(&state).await.unwrap();
    assert_eq!(head(&state, &game).files[0].hash, hash(b"device"));
    let snaps = db::snapshots(&state.db(), &game).unwrap();
    assert_eq!(snaps[0].kind, SnapshotKind::Conflict);
    assert!(!snaps[0].is_head);

    // Steam drops the sign-in: the check says so, and the status asks to connect again.
    fake.lock().unwrap().signed_out = true;
    *state.steam.web.lock().await = None;
    let err = check(&state).await.unwrap_err();
    assert!(err.is::<SignedOut>(), "{err:#}");

    // Disconnect forgets everything.
    disconnect(&state).await.unwrap();
    let st = status(&state);
    assert_eq!((st.state.as_str(), st.account), ("off", None));
    assert!(db::meta_get(&state.db(), "steam_token").unwrap().is_none());
    let _ = std::fs::remove_dir_all(&state.cfg.data);
}
