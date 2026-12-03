#![allow(dead_code)] // each test binary uses a different subset

use axum::{
    Router,
    body::Body,
    http::{Request, header},
};
use calendar::{config::Config, state::AppState};
use openidconnect::{
    Audience, EmptyAdditionalClaims, EndUserEmail, EndUserName, IssuerUrl, JsonWebKeyId, Nonce,
    PrivateSigningKey, StandardClaims, SubjectIdentifier,
    core::{
        CoreIdToken, CoreIdTokenClaims, CoreJsonWebKeySet, CoreJwsSigningAlgorithm,
        CoreRsaPrivateSigningKey,
    },
};
use serde_json::json;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

/// Test-only RSA key; never used outside these tests.
const TEST_KEY: &str = include_str!("../fixtures/oidc_test_key.pem");
pub const CLIENT_ID: &str = "cid";
pub const ALLOWED_SUB: &str = "sub-1";

fn signing_key() -> CoreRsaPrivateSigningKey {
    CoreRsaPrivateSigningKey::from_pem(TEST_KEY, Some(JsonWebKeyId::new("test-key".into())))
        .unwrap()
}

/// A mock OIDC provider serving discovery metadata and the test signing key.
pub async fn mock_oidc() -> MockServer {
    let server = MockServer::start().await;
    let uri = server.uri();
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": uri,
            "authorization_endpoint": format!("{uri}/authorize"),
            "token_endpoint": format!("{uri}/api/oidc/token"),
            "jwks_uri": format!("{uri}/.well-known/jwks.json"),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256"],
        })))
        .mount(&server)
        .await;
    let jwks = CoreJsonWebKeySet::new(vec![signing_key().as_verification_key()]);
    Mock::given(method("GET"))
        .and(path("/.well-known/jwks.json"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::to_value(&jwks).unwrap()),
        )
        .mount(&server)
        .await;
    server
}

/// A signed ID token as the provider would issue it.
pub fn id_token(issuer: &str, sub: &str, nonce: &str, email_verified: Option<bool>) -> String {
    let now = chrono::Utc::now();
    let claims = CoreIdTokenClaims::new(
        IssuerUrl::new(issuer.into()).unwrap(),
        vec![Audience::new(CLIENT_ID.into())],
        now + chrono::Duration::hours(1),
        now,
        StandardClaims::new(SubjectIdentifier::new(sub.into()))
            .set_name(Some(EndUserName::new("Test User".into()).into()))
            .set_email(Some(EndUserEmail::new("test@example.com".into())))
            .set_email_verified(email_verified),
        EmptyAdditionalClaims {},
    )
    .set_nonce(Some(Nonce::new(nonce.into())));
    let token = CoreIdToken::new(
        claims,
        &signing_key(),
        CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
        None,
        None,
    )
    .unwrap();
    serde_json::to_value(&token)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

/// Run the full login flow as `sub`. Returns the callback response's status
/// and, on success, the session cookie to send with later requests.
pub async fn login(app: &Router, oidc: &MockServer, sub: &str) -> (u16, Option<String>) {
    login_with(app, oidc, sub, None).await
}

/// [`login`] with the provider's `email_verified` claim set as given.
pub async fn login_with(
    app: &Router,
    oidc: &MockServer,
    sub: &str,
    email_verified: Option<bool>,
) -> (u16, Option<String>) {
    let res = app
        .clone()
        .oneshot(Request::get("/auth/login").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let cookie = session_cookie(&res).expect("login sets a session cookie");
    let location = url::Url::parse(res.headers()[header::LOCATION].to_str().unwrap()).unwrap();
    let q: std::collections::HashMap<_, _> = location.query_pairs().into_owned().collect();

    Mock::given(method("POST"))
        .and(path("/api/oidc/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "at",
            "token_type": "bearer",
            "expires_in": 3600,
            "id_token": id_token(&oidc.uri(), sub, &q["nonce"], email_verified),
        })))
        .up_to_n_times(1)
        .mount(oidc)
        .await;

    let res = app
        .clone()
        .oneshot(
            Request::get(format!("/auth/callback?code=the-code&state={}", q["state"]))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status().as_u16();
    // The session id is rotated on login, so the cookie changes.
    (
        status,
        session_cookie(&res).or((status == 303).then_some(cookie)),
    )
}

fn session_cookie(res: &axum::response::Response) -> Option<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("calendar_session="))
        .map(|v| v.split(';').next().unwrap().to_owned())
}

/// A Radicale-shaped multistatus response.
pub fn multistatus(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(207).set_body_raw(
        format!(
            r#"<?xml version="1.0"?><multistatus xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">{body}</multistatus>"#
        ),
        "application/xml",
    )
}

pub fn config(oidc_issuer: &str, radicale_url: &str, user: &str, password: &str) -> Config {
    config_at(":memory:", oidc_issuer, radicale_url, user, password)
}

/// [`config`] with the database at `db_path` (`:memory:` for a private one).
pub fn config_at(
    db_path: &str,
    oidc_issuer: &str,
    radicale_url: &str,
    user: &str,
    password: &str,
) -> Config {
    Config::from_parts(&config_toml(db_path, oidc_issuer, radicale_url, user, password, &Extra::default()), []).unwrap()
}

/// Extra configuration lines: `top` before the first section (e.g. `signups = true`),
/// `oidc` inside `[oidc]`, `security` inside `[security]`.
#[derive(Default)]
pub struct Extra<'a> {
    pub top: &'a str,
    pub oidc: &'a str,
    pub security: &'a str,
    /// A whole `[billing]` section, or nothing.
    pub billing: &'a str,
}

/// The test configuration as TOML.
pub fn config_toml(
    db_path: &str,
    oidc_issuer: &str,
    radicale_url: &str,
    user: &str,
    password: &str,
    extra: &Extra,
) -> String {
    let Extra { top, oidc, security, billing } = extra;
    format!(
        r#"
        public_url = "http://localhost:8080/"
        timezone = "Pacific/Auckland"
        {top}
        [security]
        encryption_key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
        {security}
        [database]
        path = "{db_path}"
        [radicale]
        url = "{radicale_url}"
        username = "{user}"
        password = "{password}"
        [oidc]
        issuer = "{oidc_issuer}"
        client_id = "{CLIENT_ID}"
        client_secret = "secret"
        {oidc}
        [owner]
        subject = "{ALLOWED_SUB}"
        {billing}
        "#
    )
}

/// The app with `top` and `oidc` added to the configuration (see [`config_toml`]).
pub async fn state_with(oidc_issuer: &str, radicale_url: &str, top: &str, oidc: &str) -> AppState {
    let toml = config_toml(":memory:", oidc_issuer, radicale_url, "me", "pw", &Extra { top, oidc, ..Extra::default() });
    AppState::new(&Config::from_parts(&toml, []).unwrap()).await.unwrap()
}

/// The app with `security` added inside `[security]` (e.g. `allow_private_hosts = true`).
pub async fn state_with_security(oidc_issuer: &str, radicale_url: &str, security: &str) -> AppState {
    let toml = config_toml(":memory:", oidc_issuer, radicale_url, "me", "pw", &Extra { security, ..Extra::default() });
    AppState::new(&Config::from_parts(&toml, []).unwrap()).await.unwrap()
}

/// The app with any extra configuration (see [`Extra`]).
pub async fn state_with_extra(oidc_issuer: &str, radicale_url: &str, extra: &Extra<'_>) -> AppState {
    let toml = config_toml(":memory:", oidc_issuer, radicale_url, "me", "pw", extra);
    AppState::new(&Config::from_parts(&toml, []).unwrap()).await.unwrap()
}

pub async fn state(oidc_issuer: &str, radicale_url: &str) -> AppState {
    AppState::new(&config(oidc_issuer, radicale_url, "me", "pw"))
        .await
        .unwrap()
}

/// The owner's view of [`state`]: their calendar account is made from the config.
pub async fn owner_state(oidc_issuer: &str, radicale_url: &str) -> calendar::state::UserState {
    state(oidc_issuer, radicale_url)
        .await
        .owner_state()
        .await
        .unwrap()
}

/// Radicale with its principal and calendar home both at /me/.
pub async fn mock_radicale() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("PROPFIND"))
        .and(path("/"))
        .respond_with(multistatus(
            r#"<response><href>/</href><propstat><prop><current-user-principal><href>/me/</href></current-user-principal></prop><status>HTTP/1.1 200 OK</status></propstat></response>"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("PROPFIND"))
        .and(path("/me/"))
        .and(wiremock::matchers::header("Depth", "0"))
        .respond_with(multistatus(
            r#"<response><href>/me/</href><propstat><prop><C:calendar-home-set><href>/me/</href></C:calendar-home-set></prop><status>HTTP/1.1 200 OK</status></propstat></response>"#,
        ))
        .mount(&server)
        .await;
    server
}

/// The app against a mock provider and a mock Radicale (see [`mock_radicale`]).
pub async fn setup() -> (Router, MockServer, MockServer) {
    let oidc = mock_oidc().await;
    let radicale = mock_radicale().await;
    let app = calendar::app(state(&oidc.uri(), &radicale.uri()).await);
    (app, oidc, radicale)
}

/// [`setup`], then log in as the allowed user. Returns the session cookie.
pub async fn signed_in() -> (Router, MockServer, String) {
    let (app, oidc, radicale) = setup().await;
    let (status, cookie) = login(&app, &oidc, ALLOWED_SUB).await;
    assert_eq!(status, 303);
    (app, radicale, cookie.unwrap())
}

/// Send a request; the status and the body as JSON (`Null` if it isn't JSON).
pub async fn send(
    app: &Router,
    req: Request<Body>,
) -> (axum::http::StatusCode, serde_json::Value) {
    use http_body_util::BodyExt;
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

/// A JSON request with the session cookie (no CSRF header).
pub fn json_req(method: &str, uri: &str, cookie: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "application/json")
}

/// Compare `actual` with `tests/snapshots/{name}.snap`. A missing snapshot is
/// written (review it before committing); `UPDATE_SNAPSHOTS=1` rewrites them all.
pub fn assert_snapshot(name: &str, actual: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(format!("{name}.snap"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap();
    assert!(
        expected == actual,
        "snapshot {name} differs\n--- expected\n{expected}\n--- actual\n{actual}"
    );
}

/// An iCalendar body with the parts that depend on the clock or randomness
/// replaced: timestamps the server stamps with "now", and the given ids.
pub fn normalize_ics(ics: &str, ids: &[&str]) -> String {
    let mut out: String = ics
        .split_inclusive("\r\n")
        .map(|line| {
            for name in ["DTSTAMP:", "LAST-MODIFIED:", "CREATED:", "COMPLETED:"] {
                if line.starts_with(name) {
                    return format!("{name}<now>\r\n");
                }
            }
            line.to_owned()
        })
        .collect();
    for (i, id) in ids.iter().enumerate() {
        out = out.replace(id, &format!("<id{i}>"));
    }
    out
}
