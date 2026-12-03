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
        json!({ "name": "Test User", "email": "test@example.com", "timezone": "Pacific/Auckland", "location": null, "shortcuts": [], "ai": false, "connected": true, "onboarded": true })
    );

    // Logging out ends the session (and, with a plain OIDC provider, has nowhere further to send you).
    let (status, body) = logout(&app, &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "redirect": null }));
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

async fn logout(app: &axum::Router, cookie: &str) -> (StatusCode, serde_json::Value) {
    send(
        app,
        Request::post("/auth/logout")
            .header(header::COOKIE, cookie)
            .header("X-Requested-With", "t")
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

fn me(cookie: &str) -> Request<Body> {
    Request::get("/api/me").header(header::COOKIE, cookie).body(Body::empty()).unwrap()
}

/// An app with open signups.
async fn signup_app() -> (axum::Router, wiremock::MockServer) {
    let oidc = common::mock_oidc().await;
    let radicale = common::mock_radicale().await;
    let state = common::state_with(&oidc.uri(), &radicale.uri(), "signups = true", "").await;
    (calendar::app(state), oidc)
}

#[tokio::test]
async fn a_new_person_can_sign_up_when_signups_are_open() {
    let (app, oidc) = signup_app().await;
    let (status, cookie) = common::login_with(&app, &oidc, "newcomer", Some(true)).await;
    assert_eq!(status, 303);

    let (status, me) = send(&app, me(&cookie.unwrap())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["email"], "test@example.com");
    assert_eq!(me["connected"], json!(false), "they still have to connect a calendar");
}

#[tokio::test]
async fn signing_up_needs_a_verified_email() {
    let (app, oidc) = signup_app().await;
    for verified in [None, Some(false)] {
        let (status, cookie) = common::login_with(&app, &oidc, "newcomer", verified).await;
        assert_eq!(status, 403, "{verified:?}");
        if let Some(cookie) = cookie {
            let (status, _) = send(&app, me(&cookie)).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
        }
    }
}

#[tokio::test]
async fn signups_stay_closed_by_default() {
    let (app, oidc, _radicale) = setup().await;
    let (status, _) = common::login_with(&app, &oidc, "newcomer", Some(true)).await;
    assert_eq!(status, 403, "a verified email isn't enough unless signups are on");
}

#[tokio::test]
async fn the_signup_form_is_requested_only_when_signups_are_open() {
    let hint = |location: &str| {
        url::Url::parse(location)
            .unwrap()
            .query_pairs()
            .any(|(k, v)| k == "screen_hint" && v == "signup")
    };
    let go = |app: axum::Router| async move {
        let res = app
            .oneshot(Request::get("/auth/login?signup=1").body(Body::empty()).unwrap())
            .await
            .unwrap();
        res.headers()[header::LOCATION].to_str().unwrap().to_owned()
    };

    let (open, _oidc) = signup_app().await;
    assert!(hint(&go(open).await));

    let (closed, _oidc, _radicale) = setup().await;
    assert!(!hint(&go(closed).await));
}

#[tokio::test]
async fn signing_out_of_auth0_also_ends_its_session() {
    let oidc = common::mock_oidc().await;
    let radicale = common::mock_radicale().await;
    let logout_url = "logout_url = \"https://acme.auth0.com/v2/logout\"";
    let state = common::state_with(&oidc.uri(), &radicale.uri(), "", logout_url).await;
    let app = calendar::app(state);
    let (_, cookie) = common::login(&app, &oidc, common::ALLOWED_SUB).await;

    let (status, body) = logout(&app, &cookie.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    let redirect = url::Url::parse(body["redirect"].as_str().unwrap()).unwrap();
    assert_eq!(redirect.host_str(), Some("acme.auth0.com"));
    let q: std::collections::HashMap<_, _> = redirect.query_pairs().into_owned().collect();
    assert_eq!(q["client_id"], common::CLIENT_ID);
    assert_eq!(q["returnTo"], "http://localhost:8080/");
}
