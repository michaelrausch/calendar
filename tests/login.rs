//! End-to-end through the HTTP layer: a real OIDC login (with a mock provider
//! that signs ID tokens), then the API, against a mocked Radicale.

mod common;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as has_header, method, path, path_regex},
};

/// Radicale with principal and home at /me/ and one calendar /me/work/.
async fn mock_radicale() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("PROPFIND"))
        .and(path("/"))
        .respond_with(common::multistatus(
            r#"<response><href>/</href><propstat><prop><current-user-principal><href>/me/</href></current-user-principal></prop><status>HTTP/1.1 200 OK</status></propstat></response>"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("PROPFIND"))
        .and(path("/me/"))
        .and(has_header("Depth", "0"))
        .respond_with(common::multistatus(
            r#"<response><href>/me/</href><propstat><prop><C:calendar-home-set><href>/me/</href></C:calendar-home-set></prop><status>HTTP/1.1 200 OK</status></propstat></response>"#,
        ))
        .mount(&server)
        .await;
    server
}

async fn setup() -> (Router, MockServer, MockServer) {
    let oidc = common::mock_oidc().await;
    let radicale = mock_radicale().await;
    let app = calendar::app(common::state(&oidc.uri(), &radicale.uri()).await);
    (app, oidc, radicale)
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn json_req(method: &str, uri: &str, cookie: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "application/json")
}

#[tokio::test]
async fn allowed_user_logs_in_and_reaches_the_api() {
    let (app, oidc, _radicale) = setup().await;
    let (status, cookie) = common::login(&app, &oidc, common::ALLOWED_SUB).await;
    assert_eq!(status, 303);
    let cookie = cookie.unwrap();

    let (status, me) = send(
        &app,
        Request::get("/api/me")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        me,
        json!({ "name": "Test User", "email": "test@example.com", "timezone": "Pacific/Auckland", "location": null })
    );

    // Logging out ends the session.
    let res = app
        .clone()
        .oneshot(
            Request::post("/auth/logout")
                .header(header::COOKIE, &cookie)
                .header("X-Requested-With", "t")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (status, _) = send(
        &app,
        Request::get("/api/me")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn other_users_are_turned_away() {
    let (app, oidc, _radicale) = setup().await;
    let (status, cookie) = common::login(&app, &oidc, "someone-else").await;
    assert_eq!(status, 403);
    if let Some(cookie) = cookie {
        let (status, _) = send(
            &app,
            Request::get("/api/me")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn creates_an_event() {
    let (app, oidc, radicale) = setup().await;
    Mock::given(method("PUT"))
        .and(path_regex(r"^/me/work/[0-9a-f-]{36}\.ics$"))
        .and(has_header("If-None-Match", "*"))
        .respond_with(ResponseTemplate::new(201).insert_header("ETag", "\"new-etag\""))
        .expect(1)
        .mount(&radicale)
        .await;
    let (_, cookie) = common::login(&app, &oidc, common::ALLOWED_SUB).await;
    let cookie = cookie.unwrap();

    let body = json!({ "title": "Dentist", "location": "Main St", "start": "2026-12-09T08:30", "end": "2026-12-09T09:30" });
    let req = json_req("POST", "/api/events/work", &cookie)
        .header("X-Requested-With", "t")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (status, saved) = send(&app, req).await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    assert_eq!(saved["calendar"], "work");
    assert_eq!(saved["etag"], "\"new-etag\"");
    assert_eq!(
        saved["resource"],
        format!("{}.ics", saved["uid"].as_str().unwrap())
    );

    let put = &radicale
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.method.as_str() == "PUT")
        .unwrap();
    let ics = String::from_utf8_lossy(&put.body);
    assert!(ics.contains("SUMMARY:Dentist\r\n"));
    assert!(ics.contains("DTSTART;TZID=Pacific/Auckland:20261209T083000\r\n"));
    assert!(ics.contains("BEGIN:VTIMEZONE"));
}

#[tokio::test]
async fn write_guards() {
    let (app, oidc, _radicale) = setup().await;
    let (_, cookie) = common::login(&app, &oidc, common::ALLOWED_SUB).await;
    let cookie = cookie.unwrap();
    let body = json!({ "title": "x", "start": "2026-12-09", "end": "2026-12-10" }).to_string();

    // No CSRF header.
    let req = json_req("POST", "/api/events/work", &cookie)
        .body(Body::from(body.clone()))
        .unwrap();
    assert_eq!(send(&app, req).await.0, StatusCode::FORBIDDEN);

    // No If-Match on an update or delete.
    for m in ["PATCH", "DELETE"] {
        let req = json_req(m, "/api/events/work/abc.ics", &cookie)
            .header("X-Requested-With", "t")
            .body(Body::from(body.clone()))
            .unwrap();
        assert_eq!(
            send(&app, req).await.0,
            StatusCode::PRECONDITION_REQUIRED,
            "{m}"
        );
    }

    // Invalid times are rejected before anything is written.
    let bad =
        json!({ "title": "x", "start": "2026-12-09T10:00", "end": "2026-12-09T09:00" }).to_string();
    let req = json_req("POST", "/api/events/work", &cookie)
        .header("X-Requested-With", "t")
        .body(Body::from(bad))
        .unwrap();
    let (status, err) = send(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("before the start"));
}
