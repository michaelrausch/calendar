//! Several people on one server: each sees only their own calendar account,
//! sessions live in the database, and the owner's account comes from the config.

mod common;

use axum::{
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

/// A Radicale (principal and calendar home at /me/) with one calendar called `name`.
async fn radicale_with_calendar(name: &str) -> MockServer {
    let server = common::mock_radicale().await;
    Mock::given(method("PROPFIND"))
        .and(path("/me/"))
        .and(header_is("Depth", "1"))
        .respond_with(common::multistatus(&format!(
            r#"<response><href>/me/cal/</href><propstat><prop>
                <resourcetype><collection/><C:calendar/></resourcetype>
                <displayname>{name}</displayname>
                <C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>"#
        )))
        .mount(&server)
        .await;
    server
}

fn get(uri: &str, cookie: &str) -> Request<Body> {
    Request::get(uri).header(header::COOKIE, cookie).body(Body::empty()).unwrap()
}

async fn calendar_names(app: &axum::Router, cookie: &str) -> Vec<String> {
    let (status, body) = send(app, get("/api/calendars", cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn each_user_sees_only_their_own_calendar_account() {
    let oidc = mock_oidc().await;
    let owners = radicale_with_calendar("Owner's calendar").await;
    let guests = radicale_with_calendar("Guest's calendar").await;
    // The mock servers are on 127.0.0.1, which only the owner may use unless the config says so.
    let state = common::state_with_security(&oidc.uri(), &owners.uri(), "allow_private_hosts = true").await;

    // A second person, added by hand with an account on a different server.
    let guest = state.store.upsert_user("guest-sub", None, None, false).await.unwrap();
    state.store.add_account(&guest.id, &guests.uri(), "guest", "pw").await.unwrap();
    let app = calendar::app(state);

    let (status, owner_cookie) = common::login(&app, &oidc, common::ALLOWED_SUB).await;
    assert_eq!(status, 303);
    let (status, guest_cookie) = common::login(&app, &oidc, "guest-sub").await;
    assert_eq!(status, 303);

    assert_eq!(calendar_names(&app, &owner_cookie.unwrap()).await, ["Owner's calendar"]);
    assert_eq!(calendar_names(&app, &guest_cookie.unwrap()).await, ["Guest's calendar"]);
}

#[tokio::test]
async fn other_people_cannot_point_the_server_at_private_addresses() {
    let oidc = mock_oidc().await;
    let owners = radicale_with_calendar("Owner's calendar").await;
    let state = common::state(&oidc.uri(), &owners.uri()).await;

    // The owner's server is on 127.0.0.1 and works; a guest's account pointing there doesn't.
    let guest = state.store.upsert_user("guest-sub", None, None, false).await.unwrap();
    state.store.add_account(&guest.id, &owners.uri(), "guest", "pw").await.unwrap();
    let app = calendar::app(state);

    let (_, owner_cookie) = common::login(&app, &oidc, common::ALLOWED_SUB).await;
    assert_eq!(calendar_names(&app, &owner_cookie.unwrap()).await, ["Owner's calendar"]);

    let (_, guest_cookie) = common::login(&app, &oidc, "guest-sub").await;
    let (status, body) = send(&app, get("/api/calendars", &guest_cookie.unwrap())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"].as_str().unwrap().contains("private network"), "{body}");
}

#[tokio::test]
async fn a_user_without_an_account_can_load_me_but_not_calendars() {
    let oidc = mock_oidc().await;
    let radicale = common::mock_radicale().await;
    let state = common::state(&oidc.uri(), &radicale.uri()).await;
    state.store.upsert_user("new-sub", None, None, false).await.unwrap();
    let app = calendar::app(state);

    let (status, cookie) = common::login(&app, &oidc, "new-sub").await;
    assert_eq!(status, 303);
    let cookie = cookie.unwrap();

    let (status, me) = send(&app, get("/api/me", &cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["connected"], json!(false));
    assert_eq!(me["timezone"], "Pacific/Auckland", "the server default applies");
    assert_eq!(me["shortcuts"], json!([]), "the owner's shortcuts aren't theirs");

    let (status, body) = send(&app, get("/api/calendars", &cookie)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("no calendar account"));
}

#[tokio::test]
async fn sessions_and_the_owner_account_survive_a_restart() {
    let dir = std::env::temp_dir().join(format!("calendar-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("calendar.db");
    let db = db.to_str().unwrap();

    let oidc = mock_oidc().await;
    let radicale = common::mock_radicale().await;
    let start = || async {
        AppState::new(&common::config_at(db, &oidc.uri(), &radicale.uri(), "me", "pw"))
            .await
            .unwrap()
    };

    let first = start().await;
    let owner_id = first.store.owner().await.unwrap().unwrap().id;
    let app = calendar::app(first);
    let (status, cookie) = common::login(&app, &oidc, common::ALLOWED_SUB).await;
    assert_eq!(status, 303);
    let cookie = cookie.unwrap();
    drop(app);

    let second = start().await;
    assert_eq!(second.store.owner().await.unwrap().unwrap().id, owner_id, "same owner");
    let app = calendar::app(second.clone());
    let (status, me): (_, Value) = send(&app, get("/api/me", &cookie)).await;
    assert_eq!(status, StatusCode::OK, "the old session still works");
    assert_eq!(me["connected"], json!(true));
    assert!(second.owner_state().await.is_ok());

    std::fs::remove_dir_all(dir).unwrap();
}

// ---- public share links belong to the person who made them ----

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

fn picnic(token: Option<&str>) -> String {
    let token = token.map(|t| format!("X-CALENDAR-SHARE-TOKEN:{t}\r\n")).unwrap_or_default();
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:u1\r\nDTSTAMP:20261201T000000Z\r\nDTSTART;TZID=Pacific/Auckland:20261210T090000\r\nDTEND;TZID=Pacific/Auckland:20261210T103000\r\nSUMMARY:Guest picnic\r\n{token}END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

async fn serve_event(server: &MockServer, body: String, times: Option<u64>) {
    let mock = Mock::given(method("GET"))
        .and(path("/me/work/abc.ics"))
        .respond_with(ResponseTemplate::new(200).insert_header("ETag", "\"server\"").set_body_string(body));
    match times {
        Some(n) => mock.up_to_n_times(n).mount(server).await,
        None => mock.mount(server).await,
    }
}

async fn accept_puts(server: &MockServer) {
    Mock::given(method("PUT"))
        .and(path("/me/work/abc.ics"))
        .respond_with(ResponseTemplate::new(204).insert_header("ETag", "\"new\""))
        .mount(server)
        .await;
}

/// Anonymous request: status and body text.
async fn public_get(app: &axum::Router, uri: &str) -> (StatusCode, String) {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let res = app.clone().oneshot(Request::get(uri).body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

struct Guest {
    app: axum::Router,
    state: AppState,
    owners: MockServer,
    guests: MockServer,
    cookie: String,
    /// Kept alive for the test's duration.
    _oidc: MockServer,
}

/// The app with a guest, who has their own calendar server, signed in.
async fn guest_with_server() -> Guest {
    let oidc = mock_oidc().await;
    let owners = common::mock_radicale().await;
    let guests = common::mock_radicale().await;
    let state = common::state_with_security(&oidc.uri(), &owners.uri(), "allow_private_hosts = true").await;
    let guest = state.store.upsert_user("guest-sub", None, None, false).await.unwrap();
    state.store.add_account(&guest.id, &guests.uri(), "guest", "pw").await.unwrap();
    let app = calendar::app(state.clone());
    let (_, cookie) = common::login(&app, &oidc, "guest-sub").await;
    Guest { app, state, owners, guests, cookie: cookie.unwrap(), _oidc: oidc }
}

#[tokio::test]
async fn a_share_link_opens_the_calendar_of_the_person_who_made_it() {
    let Guest { app, owners, guests, cookie, .. } = guest_with_server().await;

    // The guest shares their event.
    serve_event(&guests, picnic(None), Some(1)).await;
    accept_puts(&guests).await;
    let share = Request::post("/api/events/work/abc.ics/share")
        .header(header::COOKIE, &cookie)
        .header("X-Requested-With", "t")
        .header("If-Match", "\"client\"")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let (status, shared) = send(&app, share).await;
    assert_eq!(status, StatusCode::OK, "{shared}");
    let url = shared["url"].as_str().unwrap().to_owned();
    let token = url.rsplit('/').next().unwrap().to_owned();

    // Anyone with the link sees it, read from the guest's server, never the owner's.
    serve_event(&guests, picnic(Some(&token)), None).await;
    let (status, html) = public_get(&app, &url).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("Guest picnic"));
    let (status, ics) = public_get(&app, &format!("{url}/event.ics")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(ics.contains("SUMMARY:Guest picnic"));
    assert!(
        owners.received_requests().await.unwrap().iter().all(|r| r.url.path() != "/me/work/abc.ics"),
        "the owner's calendar was never asked for it"
    );

    // Unsharing turns it off (the mock still serves the old token, so it is the link record that matters).
    let unshare = Request::delete("/api/events/work/abc.ics/share")
        .header(header::COOKIE, &cookie)
        .header("X-Requested-With", "t")
        .header("If-Match", "\"client\"")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, unshare).await.0, StatusCode::OK);
    assert_eq!(public_get(&app, &url).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_link_must_name_its_own_item_and_dies_with_the_account() {
    let Guest { app, state, guests, .. } = guest_with_server().await;
    let guest = state.store.user_by_sub("guest-sub").await.unwrap().unwrap();
    state.store.add_share(&guest.id, TOKEN, "work", "abc.ics").await.unwrap();
    serve_event(&guests, picnic(Some(TOKEN)), None).await;

    assert_eq!(public_get(&app, &format!("/e/work/abc/{TOKEN}")).await.0, StatusCode::OK);
    // The right token on a different calendar or event doesn't open anything.
    assert_eq!(public_get(&app, &format!("/e/other/abc/{TOKEN}")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(public_get(&app, &format!("/e/work/xyz/{TOKEN}")).await.0, StatusCode::NOT_FOUND);

    // Disconnecting the calendar kills the link.
    state.store.delete_accounts(&guest.id).await.unwrap();
    assert_eq!(public_get(&app, &format!("/e/work/abc/{TOKEN}")).await.0, StatusCode::NOT_FOUND);
}
