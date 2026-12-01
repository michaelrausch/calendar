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
pub fn id_token(issuer: &str, sub: &str, nonce: &str) -> String {
    let now = chrono::Utc::now();
    let claims = CoreIdTokenClaims::new(
        IssuerUrl::new(issuer.into()).unwrap(),
        vec![Audience::new(CLIENT_ID.into())],
        now + chrono::Duration::hours(1),
        now,
        StandardClaims::new(SubjectIdentifier::new(sub.into()))
            .set_name(Some(EndUserName::new("Test User".into()).into()))
            .set_email(Some(EndUserEmail::new("test@example.com".into()))),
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
            "id_token": id_token(&oidc.uri(), sub, &q["nonce"]),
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
    let toml = format!(
        r#"
        public_url = "http://localhost:8080/"
        timezone = "Pacific/Auckland"
        [radicale]
        url = "{radicale_url}"
        username = "{user}"
        password = "{password}"
        [oidc]
        issuer = "{oidc_issuer}"
        client_id = "{CLIENT_ID}"
        client_secret = "secret"
        allowed_subject = "{ALLOWED_SUB}"
        "#
    );
    Config::from_parts(&toml, []).unwrap()
}

pub async fn state(oidc_issuer: &str, radicale_url: &str) -> AppState {
    AppState::new(&config(oidc_issuer, radicale_url, "me", "pw"))
        .await
        .unwrap()
}
