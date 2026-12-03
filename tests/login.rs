//! Logging in through a mock OIDC provider that signs real ID tokens, and
//! using the session afterwards.

mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::{send, setup};
use serde_json::json;
use tower::ServiceExt;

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
        json!({ "name": "Test User", "email": "test@example.com", "timezone": "Pacific/Auckland", "location": null, "shortcuts": [], "ai": false, "connected": true })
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
