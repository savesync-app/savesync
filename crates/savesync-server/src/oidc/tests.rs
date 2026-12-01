//! Sign-in against a fake OpenID Connect provider (made like Pocket ID): discovery, keys, the code
//! exchange with PKCE, and every way an ID token can be wrong.

use super::*;
use crate::state::{AppState, ServerConfig};
use axum::extract::State as AxState;
use axum::extract::Query;
use axum::response::Redirect;
use axum::routing::post;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use std::sync::Arc;

/// What the fake provider puts in the next ID token, and what it saw.
#[derive(Default)]
struct Provider {
    issuer: String,
    /// Changes to the claims of the next token.
    tweak: Option<Box<dyn Fn(&mut serde_json::Value) + Send + Sync>>,
    /// Sign with another key than the published one.
    wrong_key: bool,
    /// The nonce and PKCE challenge from the sign-in URL ("the browser" brings them).
    nonce: String,
    challenge: String,
    /// What the token endpoint got.
    verifier: String,
    basic_auth: Option<String>,
}

type Fake = Arc<Mutex<Provider>>;

struct Keys {
    pkcs8: Vec<u8>,
    other: Vec<u8>,
    jwk: serde_json::Value,
}

fn keys() -> Keys {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap().as_ref().to_vec();
    let other = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap().as_ref().to_vec();
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &rng).unwrap();
    let point = pair.public_key().as_ref(); // 0x04 || x || y
    let jwk = serde_json::json!({
        "kty": "EC", "crv": "P-256", "kid": "k1", "use": "sig", "alg": "ES256",
        "x": URL_SAFE_NO_PAD.encode(&point[1..33]), "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
    });
    Keys { pkcs8, other, jwk }
}

async fn fake_provider(keys: Arc<Keys>) -> (String, Fake) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let fake: Fake = Arc::new(Mutex::new(Provider { issuer: issuer.clone(), ..Default::default() }));
    let i = issuer.clone();
    let k = keys.clone();
    let app = Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(move || {
                let i = i.clone();
                async move {
                    Json(serde_json::json!({
                        "issuer": i,
                        "authorization_endpoint": format!("{i}/authorize"),
                        "token_endpoint": format!("{i}/api/oidc/token"),
                        "jwks_uri": format!("{i}/.well-known/jwks.json"),
                        "scopes_supported": ["openid", "profile", "email", "groups"],
                        "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "none"],
                    }))
                }
            }),
        )
        .route("/.well-known/jwks.json", get(move || { let k = k.clone(); async move { Json(serde_json::json!({ "keys": [k.jwk] })) } }))
        .route("/api/oidc/token", post(token))
        .route("/authorize", get(authorize))
        .with_state((fake.clone(), keys));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (issuer, fake)
}

/// The provider's sign-in page: says yes at once and sends the browser back with a code.
async fn authorize(AxState((fake, _)): AxState<(Fake, Arc<Keys>)>, Query(q): Query<HashMap<String, String>>) -> Response {
    let mut f = fake.lock().unwrap();
    f.nonce = q.get("nonce").cloned().unwrap_or_default();
    f.challenge = q.get("code_challenge").cloned().unwrap_or_default();
    let back = format!("{}?code=the-code&state={}", q["redirect_uri"], url_encode(&q["state"]));
    Redirect::to(&back).into_response()
}

async fn token(
    AxState((fake, keys)): AxState<(Fake, Arc<Keys>)>,
    headers: HeaderMap,
    axum::Form(form): axum::Form<HashMap<String, String>>,
) -> Response {
    let mut f = fake.lock().unwrap();
    f.verifier = form.get("code_verifier").cloned().unwrap_or_default();
    f.basic_auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).map(String::from);
    // PKCE: the verifier must hash to the challenge from the sign-in URL.
    let hashed = URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, f.verifier.as_bytes()));
    if form.get("code").map(String::as_str) != Some("the-code") || hashed != f.challenge {
        return (axum::http::StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid_grant" }))).into_response();
    }
    let mut claims = serde_json::json!({
        "iss": f.issuer, "aud": "savesync", "sub": "u1", "email": "felix@example.com",
        "preferred_username": "felix", "name": "Felix", "groups": ["gamers"],
        "nonce": f.nonce, "iat": now(), "exp": now() + 300,
    });
    if let Some(t) = &f.tweak {
        t(&mut claims);
    }
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::ES256);
    header.kid = Some("k1".into());
    let der = if f.wrong_key { &keys.other } else { &keys.pkcs8 };
    let id_token = jsonwebtoken::encode(&header, &claims, &jsonwebtoken::EncodingKey::from_ec_der(der)).unwrap();
    Json(serde_json::json!({ "access_token": "a", "token_type": "Bearer", "id_token": id_token })).into_response()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn server() -> Shared {
    let mut cfg = ServerConfig::from_env();
    cfg.data = std::env::temp_dir().join(format!("savesync-oidc-test-{}", rand::random::<u64>()));
    cfg.metadata = false;
    AppState::new(cfg).unwrap().0
}

fn configure(s: &Shared, issuer: &str, secret: &str, allowed: &[&str]) {
    save(
        s,
        &OidcConfig {
            name: "Felo ID".into(),
            issuer: issuer.into(),
            client_id: "savesync".into(),
            client_secret: secret.into(),
            allowed: allowed.iter().map(|a| a.to_string()).collect(),
            password_login: true,
        },
    )
    .unwrap();
}

/// What the browser does: start, read state and nonce from the provider's URL, come back.
async fn sign_in(s: &Shared, fake: &Fake, state_override: Option<&str>) -> Result<(Claims, String)> {
    let url = reqwest::Url::parse(&start(s, "https://saves.example.com", "/settings").await?)?;
    let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(q["redirect_uri"], "https://saves.example.com/api/auth/oidc/callback");
    assert_eq!(q["code_challenge_method"], "S256");
    assert!(q["scope"].contains("groups"));
    {
        let mut f = fake.lock().unwrap();
        f.nonce = q["nonce"].clone();
        f.challenge = q["code_challenge"].clone();
    }
    finish(s, state_override.unwrap_or(&q["state"]), "the-code").await
}

#[tokio::test]
async fn signs_in_with_pkce_and_a_checked_id_token() {
    let k = Arc::new(keys());
    let (issuer, fake) = fake_provider(k).await;
    let s = server();
    configure(&s, &issuer, "s3cret", &[]);
    let (who, back) = sign_in(&s, &fake, None).await.unwrap();
    assert_eq!(who.display(), "Felix");
    assert_eq!(back, "/settings");
    // The secret went as Basic auth, the verifier matched the challenge.
    assert_eq!(fake.lock().unwrap().basic_auth.as_deref(), Some(format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("savesync:s3cret")).as_str()));
    assert!(s.oidc.worked_with(&config(&s).unwrap()));

    // A state can be used once.
    let url = reqwest::Url::parse(&start(&s, "https://x", "/").await.unwrap()).unwrap();
    let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1.to_string();
    fake.lock().unwrap().nonce = url.query_pairs().find(|(k, _)| k == "nonce").unwrap().1.to_string();
    fake.lock().unwrap().challenge = url.query_pairs().find(|(k, _)| k == "code_challenge").unwrap().1.to_string();
    finish(&s, &state, "the-code").await.unwrap();
    assert!(finish(&s, &state, "the-code").await.unwrap_err().to_string().contains("expired or was already used"));
}

#[tokio::test]
async fn a_public_client_sends_no_secret() {
    let (issuer, fake) = fake_provider(Arc::new(keys())).await;
    let s = server();
    configure(&s, &issuer, "", &[]);
    sign_in(&s, &fake, None).await.unwrap();
    assert_eq!(fake.lock().unwrap().basic_auth, None);
}

#[tokio::test]
async fn bad_id_tokens_are_refused() {
    let (issuer, fake) = fake_provider(Arc::new(keys())).await;
    let s = server();
    configure(&s, &issuer, "s", &[]);

    type Tweak = Box<dyn Fn(&mut serde_json::Value) + Send + Sync>;
    let cases: Vec<(&str, Tweak)> = vec![
        ("another audience", Box::new(|c| c["aud"] = "other-app".into())),
        ("another issuer", Box::new(|c| c["iss"] = "https://evil.example".into())),
        ("expired", Box::new(|c| c["exp"] = (now() - 3600).into())),
        ("another nonce", Box::new(|c| c["nonce"] = "replayed".into())),
        ("no nonce", Box::new(|c| { c.as_object_mut().unwrap().remove("nonce"); })),
    ];
    for (what, tweak) in cases {
        fake.lock().unwrap().tweak = Some(tweak);
        assert!(sign_in(&s, &fake, None).await.is_err(), "{what} was accepted");
    }
    fake.lock().unwrap().tweak = None;

    // Signed with a key the provider does not publish.
    fake.lock().unwrap().wrong_key = true;
    let e = sign_in(&s, &fake, None).await.unwrap_err();
    assert!(e.to_string().contains("not valid"), "{e}");
    fake.lock().unwrap().wrong_key = false;

    // A made-up state.
    assert!(sign_in(&s, &fake, Some("guessed")).await.is_err());
    // And it all works again.
    sign_in(&s, &fake, None).await.unwrap();
}

#[tokio::test]
async fn only_allowed_people_get_in() {
    let (issuer, fake) = fake_provider(Arc::new(keys())).await;
    let s = server();
    configure(&s, &issuer, "s", &["someone@example.com"]);
    let e = sign_in(&s, &fake, None).await.unwrap_err();
    assert!(e.to_string().contains("may not use"), "{e}");
    // By group, user name or email, ignoring case.
    for allowed in ["Gamers", "felix", "FELIX@example.com"] {
        configure(&s, &issuer, "s", &[allowed]);
        sign_in(&s, &fake, None).await.unwrap_or_else(|e| panic!("{allowed}: {e}"));
    }
}

#[tokio::test]
async fn a_wrong_issuer_address_is_caught_when_saving() {
    let (issuer, _fake) = fake_provider(Arc::new(keys())).await;
    let s = server();
    assert!(discover(&s.http, &issuer).await.is_ok());
    assert!(discover(&s.http, &format!("{issuer}/other")).await.is_err());
    assert!(discover(&s.http, "http://127.0.0.1:9").await.is_err());
}

#[test]
fn return_pages_stay_in_the_console() {
    assert_eq!(safe_return("/settings"), "/settings");
    assert_eq!(safe_return("//evil.example"), "/");
    assert_eq!(safe_return("https://evil.example"), "/");
    assert_eq!(safe_return("/a?b=c"), "/");
}

#[tokio::test]
async fn the_password_can_only_be_turned_off_after_a_sign_in() {
    let (issuer, fake) = fake_provider(Arc::new(keys())).await;
    let s = server();
    configure(&s, &issuer, "s", &[]);
    assert!(password_allowed(&s));
    let mut c = config(&s).unwrap();
    assert!(!s.oidc.worked_with(&c));
    sign_in(&s, &fake, None).await.unwrap();
    assert!(s.oidc.worked_with(&c));
    c.password_login = false;
    save(&s, &c).unwrap();
    assert!(!password_allowed(&s));
}

/// The whole way through HTTP, as a browser goes it: the console's button, the provider, back.
#[tokio::test]
async fn a_browser_signs_in_and_gets_a_session() {
    let (issuer, _fake) = fake_provider(Arc::new(keys())).await;
    let s = server();
    configure(&s, &issuer, "s3cret", &[]);
    let app = Router::new().nest("/api", crate::api::router(s.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let location = |r: &reqwest::Response| r.headers()[header::LOCATION].to_str().unwrap().to_string();

    let m: serde_json::Value = http.get(format!("{base}/api/auth/methods")).send().await.unwrap().json().await.unwrap();
    assert_eq!(m["oidc"]["name"], "Felo ID");
    assert_eq!(m["password"], true);

    let r = http.get(format!("{base}/api/auth/oidc/start?return_to=/settings")).send().await.unwrap();
    let to_provider = location(&r);
    assert!(to_provider.starts_with(&format!("{issuer}/authorize?")), "{to_provider}");
    let r = http.get(&to_provider).send().await.unwrap();
    let back = location(&r);
    assert!(back.starts_with(&format!("{base}/api/auth/oidc/callback?")), "{back}");
    let r = http.get(&back).send().await.unwrap();
    assert_eq!(location(&r), format!("{base}/#/settings"));
    let cookie = r.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
    let me: serde_json::Value = http.get(format!("{base}/api/me")).header(header::COOKIE, &cookie).send().await.unwrap().json().await.unwrap();
    assert_eq!(me["role"], "admin");

    // The same callback again: refused, back to the sign-in page with the reason.
    let r = http.get(&back).send().await.unwrap();
    assert!(location(&r).starts_with(&format!("{base}/?sso_error=")), "{}", location(&r));
    assert!(r.headers().get(header::SET_COOKIE).is_none());

    // With the password turned off, it no longer signs in or pairs.
    let mut c = config(&s).unwrap();
    c.password_login = false;
    save(&s, &c).unwrap();
    crate::db::meta_set(&s.db(), "admin_password", &crate::auth::hash_password("pw123456").unwrap()).unwrap();
    let r = http.post(format!("{base}/api/login")).json(&serde_json::json!({ "password": "pw123456" })).send().await.unwrap();
    assert_eq!(r.status(), 403);
    let r = http
        .post(format!("{base}/api/pair"))
        .json(&serde_json::json!({ "password": "pw123456", "name": "x", "platform": "linux" }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
}
