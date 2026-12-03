//! Connecting a CalDAV server to your own account: the flow works against
//! different server layouts, fails clearly, and saves nothing unless the login works.

mod common;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use calendar::state::AppState;
use common::{mock_oidc, send};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as header_is, method, path},
};

const DAV_USER: &str = "guest-sub";

/// A server with the principal, calendar home and one calendar all under `prefix`
/// (like Nextcloud's `/remote.php/dav/`). `prefix` ends in `/`.
async fn dav_under(prefix: &str, calendar: &str) -> MockServer {
    let server = MockServer::start().await;
    let ok = |body: String| common::multistatus(&body);
    Mock::given(method("PROPFIND"))
        .and(path(prefix))
        .and(header_is("Depth", "0"))
        .respond_with(ok(format!(
            r#"<response><href>{prefix}</href><propstat><prop><current-user-principal><href>{prefix}me/</href></current-user-principal></prop><status>HTTP/1.1 200 OK</status></propstat></response>"#
        )))
        .mount(&server)
        .await;
    Mock::given(method("PROPFIND"))
        .and(path(format!("{prefix}me/")))
        .and(header_is("Depth", "0"))
        .respond_with(ok(format!(
            r#"<response><href>{prefix}me/</href><propstat><prop><C:calendar-home-set><href>{prefix}me/</href></C:calendar-home-set></prop><status>HTTP/1.1 200 OK</status></propstat></response>"#
        )))
        .mount(&server)
        .await;
    Mock::given(method("PROPFIND"))
        .and(path(format!("{prefix}me/")))
        .and(header_is("Depth", "1"))
        .respond_with(ok(format!(
            r#"<response><href>{prefix}me/cal/</href><propstat><prop>
                <resourcetype><collection/><C:calendar/></resourcetype>
                <displayname>{calendar}</displayname>
                <C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>"#
        )))
        .mount(&server)
        .await;
    server
}

struct World {
    app: Router,
    state: AppState,
    cookie: String,
    /// Kept alive for the test's duration.
    _oidc: MockServer,
}

/// The app with a guest (no calendar account yet) signed in. `security` is added to `[security]`.
async fn world(security: &str) -> (World, MockServer) {
    let oidc = mock_oidc().await;
    let owners = dav_under("/", "Owner's calendar").await;
    let state = common::state_with_security(&oidc.uri(), &owners.uri(), security).await;
    state.store.upsert_user(DAV_USER, None, None, false).await.unwrap();
    let app = calendar::app(state.clone());
    let (status, cookie) = common::login(&app, &oidc, DAV_USER).await;
    assert_eq!(status, 303);
    (World { app, state, cookie: cookie.unwrap(), _oidc: oidc }, owners)
}

const PRIVATE_OK: &str = "allow_private_hosts = true";

impl World {
    fn req(&self, method: &str, uri: &str, body: Option<Value>) -> Request<Body> {
        let b = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, &self.cookie)
            .header("X-Requested-With", "t");
        match body {
            Some(v) => b.header(header::CONTENT_TYPE, "application/json").body(Body::from(v.to_string())).unwrap(),
            None => b.body(Body::empty()).unwrap(),
        }
    }

    async fn connect(&self, url: &str, user: &str, password: &str) -> (StatusCode, Value) {
        send(&self.app, self.req("PUT", "/api/account", Some(json!({ "url": url, "username": user, "password": password })))).await
    }

    async fn get(&self, uri: &str) -> (StatusCode, Value) {
        send(&self.app, self.req("GET", uri, None)).await
    }
}

#[tokio::test]
async fn connecting_a_server_saves_an_encrypted_account_and_shows_its_calendars() {
    let (w, _owners) = world(PRIVATE_OK).await;
    let mine = dav_under("/", "Guest's calendar").await;

    let (status, body) = w.get("/api/account").await;
    assert_eq!((status, &body["connected"]), (StatusCode::OK, &json!(false)));

    let (status, body) = w.connect(&mine.uri(), "ann", "s3cret").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["calendars"], json!(["Guest's calendar"]));
    assert_eq!(body["username"], "ann");
    assert!(!body.to_string().contains("s3cret"), "the password is never sent back");

    let (_, account) = w.get("/api/account").await;
    assert_eq!(account["connected"], json!(true));
    assert_eq!(account["username"], "ann");
    assert!(account.get("password").is_none());

    let (_, me) = w.get("/api/me").await;
    assert_eq!(me["connected"], json!(true));
    let (status, calendars) = w.get("/api/calendars").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(calendars[0]["name"], "Guest's calendar");

    let (raw,): (String,) = sqlx::query_as("SELECT password FROM caldav_accounts WHERE username = 'ann'")
        .fetch_one(w.state.store.pool())
        .await
        .unwrap();
    assert!(raw.starts_with("v1:") && !raw.contains("s3cret"), "stored encrypted: {raw}");
}

#[tokio::test]
async fn a_wrong_password_is_reported_and_nothing_is_saved() {
    let (w, _owners) = world(PRIVATE_OK).await;
    let server = MockServer::start().await;
    Mock::given(method("PROPFIND")).respond_with(ResponseTemplate::new(401)).mount(&server).await;

    let (status, body) = w.connect(&server.uri(), "ann", "wrong").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let message = body["error"].as_str().unwrap();
    assert!(message.contains("username or password") && message.contains("app-specific"), "{message}");
    assert!(!message.contains("wrong"), "the password isn't echoed");

    let (_, account) = w.get("/api/account").await;
    assert_eq!(account["connected"], json!(false));
}

#[tokio::test]
async fn something_that_is_not_a_caldav_server_is_reported() {
    let (w, _owners) = world(PRIVATE_OK).await;
    let server = MockServer::start().await; // answers 404 to everything
    let (status, body) = w.connect(&server.uri(), "ann", "pw").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("doesn't seem to be a CalDAV"), "{body}");
}

#[tokio::test]
async fn private_addresses_are_refused_for_other_people_and_nothing_is_contacted() {
    let (w, _owners) = world("").await;
    let mine = dav_under("/", "Guest's calendar").await;

    let (status, body) = w.connect(&mine.uri(), "ann", "pw").await; // 127.0.0.1
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("private network"), "{body}");
    assert!(mine.received_requests().await.unwrap().is_empty(), "the server was never contacted");

    for url in ["http://169.254.169.254/latest/meta-data/", "http://localhost:5232/", "http://radicale/", "ftp://example.com/", "https://u:p@example.com/"] {
        let (status, body) = w.connect(url, "ann", "pw").await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}: {body}");
    }
    let (_, account) = w.get("/api/account").await;
    assert_eq!(account["connected"], json!(false));
}

#[tokio::test]
async fn a_bare_domain_finds_the_service_through_well_known() {
    let (w, _owners) = world(PRIVATE_OK).await;
    // Like Nextcloud: the service lives under /remote.php/dav/, advertised by a redirect.
    let server = dav_under("/remote.php/dav/", "Nextcloud calendar").await;
    Mock::given(method("PROPFIND"))
        .and(path("/.well-known/caldav"))
        .respond_with(ResponseTemplate::new(301).insert_header("Location", "/remote.php/dav/"))
        .mount(&server)
        .await;

    let (status, body) = w.connect(&server.uri(), "ann", "pw").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["calendars"], json!(["Nextcloud calendar"]));
    assert!(body["url"].as_str().unwrap().ends_with("/remote.php/dav/"), "{body}");

    let (status, calendars) = w.get("/api/calendars").await;
    assert_eq!((status, calendars[0]["name"].clone()), (StatusCode::OK, json!("Nextcloud calendar")));
}

#[tokio::test]
async fn a_full_url_is_used_as_given() {
    let (w, _owners) = world(PRIVATE_OK).await;
    let server = dav_under("/dav/", "Deep calendar").await;
    let (status, body) = w.connect(&format!("{}/dav/", server.uri()), "ann", "pw").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["calendars"], json!(["Deep calendar"]));
}

#[tokio::test]
async fn connecting_again_replaces_the_account_and_disconnecting_removes_it() {
    let (w, _owners) = world(PRIVATE_OK).await;
    let one = dav_under("/", "First").await;
    let two = dav_under("/", "Second").await;

    assert_eq!(w.connect(&one.uri(), "ann", "pw").await.0, StatusCode::OK);
    assert_eq!(w.connect(&two.uri(), "ann", "pw").await.0, StatusCode::OK);
    let (_, calendars) = w.get("/api/calendars").await;
    assert_eq!(calendars[0]["name"], "Second", "the new server is used");
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM caldav_accounts WHERE username = 'ann'")
        .fetch_one(w.state.store.pool())
        .await
        .unwrap();
    assert_eq!(n, 1);

    // A failed attempt leaves the working account alone.
    let broken = MockServer::start().await;
    Mock::given(method("PROPFIND")).respond_with(ResponseTemplate::new(401)).mount(&broken).await;
    assert_eq!(w.connect(&broken.uri(), "ann", "bad").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(w.get("/api/calendars").await.1[0]["name"], "Second");

    let (status, _) = send(&w.app, w.req("DELETE", "/api/account", None)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(w.get("/api/account").await.1["connected"], json!(false));
    assert_eq!(w.get("/api/calendars").await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_form_is_validated_and_attempts_are_limited() {
    let (w, _owners) = world(PRIVATE_OK).await;
    for (url, user, pw) in [("", "ann", "pw"), ("http://x.example.com", "", "pw"), ("http://x.example.com", "ann", "")] {
        let (status, body) = w.connect(url, user, pw).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(body["error"].as_str().unwrap().contains("enter the server address"), "{body}");
    }

    let broken = MockServer::start().await;
    Mock::given(method("PROPFIND")).respond_with(ResponseTemplate::new(401)).mount(&broken).await;
    let mut last = Value::Null;
    for _ in 0..11 {
        last = w.connect(&broken.uri(), "ann", "bad").await.1;
    }
    assert!(last["error"].as_str().unwrap().contains("too many attempts"), "{last}");
}

#[tokio::test]
async fn the_account_routes_need_a_login() {
    let (w, _owners) = world(PRIVATE_OK).await;
    let (status, _) = send(&w.app, Request::get("/api/account").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
