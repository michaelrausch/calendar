//! The public share routes (`/e/...`): no login, only the token.

mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::{assert_snapshot, setup};
use http_body_util::BodyExt;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as has_header, method, path},
};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// A weekly series, so there is always a next occurrence to show.
fn shared_event() -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:u1\r\nDTSTAMP:20261201T000000Z\r\nDTSTART;TZID=Pacific/Auckland:20261210T090000\r\nDTEND;TZID=Pacific/Auckland:20261210T103000\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:Picnic <3\r\nLOCATION:Botanic Garden\r\nATTENDEE:mailto:a@example.com\r\nX-CALENDAR-SHARE-TOKEN:{TOKEN}\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

async fn serve(radicale: &MockServer, at: &str, status: u16, body: &str) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(radicale)
        .await;
}

/// The calendar list, so the page can take the calendar's colour.
async fn serve_calendars(radicale: &MockServer) {
    Mock::given(method("PROPFIND"))
        .and(path("/me/"))
        .and(has_header("Depth", "1"))
        .respond_with(common::multistatus(
            r##"<response><href>/me/work/</href><propstat><prop><resourcetype><collection/><C:calendar/></resourcetype><displayname>Work</displayname><ICAL:calendar-color>#FF8800FF</ICAL:calendar-color></prop><status>HTTP/1.1 200 OK</status></propstat></response>"##,
        ))
        .mount(radicale)
        .await;
}

async fn get(app: &axum::Router, uri: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let res = app
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn page_for_a_valid_token() {
    let (app, _oidc, radicale) = setup().await;
    serve(&radicale, "/me/work/abc.ics", 200, &shared_event()).await;
    serve_calendars(&radicale).await;

    let (status, headers, html) = get(&app, &format!("/e/work/abc/{TOKEN}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        headers[header::CONTENT_SECURITY_POLICY],
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'"
    );
    assert!(html.contains("<h1>Picnic &lt;3</h1>"));
    assert!(html.contains("--c:#ff8800;"), "calendar colour");
    assert!(html.contains("Every week"));
    assert!(html.contains(&format!(r#"href="/e/work/abc/{TOKEN}/event.ics""#)));
    assert!(!html.contains("{{COLOR}}") && !html.contains("{{INK}}"));
}

#[tokio::test]
async fn ics_download_is_the_public_copy() {
    let (app, _oidc, radicale) = setup().await;
    serve(&radicale, "/me/work/abc.ics", 200, &shared_event()).await;

    let (status, headers, ics) = get(&app, &format!("/e/work/abc/{TOKEN}/event.ics")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/calendar; charset=utf-8");
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"picnic-3.ics\""
    );
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_snapshot("share_download", &ics);
}

#[tokio::test]
async fn resource_without_ics_extension() {
    let (app, _oidc, radicale) = setup().await;
    serve(&radicale, "/me/work/plain", 200, &shared_event()).await;
    let (status, _, ics) = get(&app, &format!("/e/work/plain/{TOKEN}/event.ics")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(ics.contains("SUMMARY:Picnic <3"));
}

#[tokio::test]
async fn wrong_or_malformed_tokens_are_gone() {
    let (app, _oidc, radicale) = setup().await;
    serve(&radicale, "/me/work/abc.ics", 200, &shared_event()).await;
    let other = "f".repeat(32);
    for uri in [
        format!("/e/work/abc/{other}"),
        format!("/e/work/abc/{other}/event.ics"),
        "/e/work/abc/short".to_owned(),
        format!("/e/work/missing/{TOKEN}"),
    ] {
        let (status, headers, html) = get(&app, &uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_snapshot("share_gone", &html);
    }
}

#[tokio::test]
async fn unshared_event_is_gone() {
    let (app, _oidc, radicale) = setup().await;
    let unshared = shared_event().replace(&format!("X-CALENDAR-SHARE-TOKEN:{TOKEN}\r\n"), "");
    serve(&radicale, "/me/work/abc.ics", 200, &unshared).await;
    let (status, _, _) = get(&app, &format!("/e/work/abc/{TOKEN}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn calendar_server_errors() {
    let (app, _oidc, radicale) = setup().await;
    serve(&radicale, "/me/work/abc.ics", 500, "boom").await;
    let (status, _, html) = get(&app, &format!("/e/work/abc/{TOKEN}")).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_snapshot("share_server_error", &html);
}
