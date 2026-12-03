//! Leaving the service (export, deletion), keeping people's data apart, and the
//! public sign-in info and health check.

mod common;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use calendar::state::AppState;
use common::{Extra, mock_oidc, send};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

struct World {
    app: Router,
    state: AppState,
    paddle: MockServer,
    oidc: MockServer,
    _radicale: MockServer,
}

struct Person {
    id: String,
    cookie: String,
}

async fn world() -> World {
    let oidc = mock_oidc().await;
    let radicale = common::mock_radicale().await;
    let paddle = MockServer::start().await;
    let config = format!(
        r#"[billing]
        api_key = "k"
        webhook_secret = "w"
        price_id = "pri_1"
        client_token = "test_t"
        trial_days = 14
        api_url = "{}"
        [legal]
        terms_url = "https://example.com/terms"
        privacy_url = "https://example.com/privacy""#,
        paddle.uri()
    );
    let state = common::state_with_extra(
        &oidc.uri(),
        &radicale.uri(),
        &Extra { billing: &config, security: "allow_private_hosts = true", top: "signups = true", ..Extra::default() },
    )
    .await;
    let app = calendar::app(state.clone());
    World { app, state, paddle, oidc, _radicale: radicale }
}

impl World {
    /// Someone with a calendar account, settings, a share link, signed in.
    async fn person(&self, sub: &str) -> Person {
        let user = self.state.store.upsert_user(sub, Some(sub), Some(&format!("{sub}@example.com")), false).await.unwrap();
        self.state.store.add_account(&user.id, &self._radicale.uri(), &format!("{sub}-dav"), "secret-pw").await.unwrap();
        self.state.store.add_share(&user.id, &format!("token-{sub}"), "cal", &format!("{sub}.ics")).await.unwrap();
        let (status, cookie) = common::login(&self.app, &self.oidc, sub).await;
        assert_eq!(status, 303);
        Person { id: user.id, cookie: cookie.unwrap() }
    }

    async fn call(&self, who: &Person, verb: &str, uri: &str) -> (StatusCode, Value) {
        let req = common::json_req(verb, uri, &who.cookie)
            .header("x-requested-with", "test")
            .body(Body::empty())
            .unwrap();
        send(&self.app, req).await
    }
}

#[tokio::test]
async fn export_holds_your_own_data_and_never_the_password() {
    let w = world().await;
    let ann = w.person("ann").await;
    let _bob = w.person("bob").await;

    let (status, data) = w.call(&ann, "GET", "/api/export").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["profile"]["email"], "test@example.com"); // what the mock provider reports
    assert_eq!(data["calendar_account"]["username"], "ann-dav");
    assert_eq!(data["share_links"][0]["token"], "token-ann");
    let text = data.to_string();
    assert!(!text.contains("secret-pw"), "no password in the export");
    assert!(!text.contains("bob"), "nothing of anyone else's: {text}");
}

#[tokio::test]
async fn deleting_an_account_removes_it_and_only_it() {
    let w = world().await;
    let ann = w.person("ann").await;
    let bob = w.person("bob").await;

    let (status, _) = w.call(&ann, "DELETE", "/api/profile").await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    assert!(w.state.store.user_by_id(&ann.id).await.unwrap().is_none());
    assert!(w.state.store.account_for(&ann.id).await.unwrap().is_none());
    assert!(w.state.store.share("token-ann").await.unwrap().is_none(), "her public link is dead");
    // Her session is gone too.
    assert_eq!(w.call(&ann, "GET", "/api/me").await.0, StatusCode::UNAUTHORIZED);

    // Bob is untouched.
    assert_eq!(w.call(&bob, "GET", "/api/me").await.0, StatusCode::OK);
    assert!(w.state.store.account_for(&bob.id).await.unwrap().is_some());
    assert!(w.state.store.share("token-bob").await.unwrap().is_some());
}

#[tokio::test]
async fn the_owner_cannot_delete_their_account_this_way() {
    let w = world().await;
    let owner = w.state.store.upsert_user(common::ALLOWED_SUB, None, None, true).await.unwrap();
    let (status, cookie) = common::login(&w.app, &w.oidc, common::ALLOWED_SUB).await;
    assert_eq!(status, 303);
    let who = Person { id: owner.id.clone(), cookie: cookie.unwrap() };
    assert_eq!(w.call(&who, "DELETE", "/api/profile").await.0, StatusCode::FORBIDDEN);
    assert!(w.state.store.user_by_id(&owner.id).await.unwrap().is_some());
}

fn subscribed(w: &World, p: &Person) -> calendar::store::SubscriptionRow {
    let _ = w;
    calendar::store::SubscriptionRow {
        user_id: p.id.clone(),
        customer_id: "ctm_1".into(),
        subscription_id: "sub_1".into(),
        status: "active".into(),
        ends_at: None,
        occurred_at: 1,
    }
}

#[tokio::test]
async fn deleting_cancels_the_subscription_first() {
    let w = world().await;
    let ann = w.person("ann").await;
    w.state.store.save_subscription(&subscribed(&w, &ann)).await.unwrap();
    Mock::given(method("POST"))
        .and(path("/subscriptions/sub_1/cancel"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": {} })))
        .expect(1)
        .mount(&w.paddle)
        .await;

    assert_eq!(w.call(&ann, "DELETE", "/api/profile").await.0, StatusCode::NO_CONTENT);
    let sent: Value = serde_json::from_slice(&w.paddle.received_requests().await.unwrap()[0].body).unwrap();
    assert_eq!(sent["effective_from"], "immediately");
    assert!(w.state.store.user_by_id(&ann.id).await.unwrap().is_none());
}

#[tokio::test]
async fn if_the_subscription_cannot_be_cancelled_nothing_is_deleted() {
    let w = world().await;
    let ann = w.person("ann").await;
    w.state.store.save_subscription(&subscribed(&w, &ann)).await.unwrap();
    Mock::given(method("POST"))
        .and(path("/subscriptions/sub_1/cancel"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&w.paddle)
        .await;

    assert_eq!(w.call(&ann, "DELETE", "/api/profile").await.0, StatusCode::BAD_GATEWAY);
    assert!(w.state.store.user_by_id(&ann.id).await.unwrap().is_some(), "still there, to retry");
    assert_eq!(w.call(&ann, "GET", "/api/me").await.0, StatusCode::OK, "still signed in");
}

#[tokio::test]
async fn people_only_ever_see_their_own_connection() {
    let w = world().await;
    let ann = w.person("ann").await;
    let bob = w.person("bob").await;
    let (_, a) = w.call(&ann, "GET", "/api/account").await;
    let (_, b) = w.call(&bob, "GET", "/api/account").await;
    assert_eq!(a["username"], "ann-dav");
    assert_eq!(b["username"], "bob-dav");
    // Disconnecting one leaves the other.
    w.call(&ann, "DELETE", "/api/account").await;
    assert_eq!(w.call(&ann, "GET", "/api/account").await.1["connected"], false);
    assert_eq!(w.call(&bob, "GET", "/api/account").await.1["connected"], true);
}

#[tokio::test]
async fn sign_in_info_is_public_and_health_checks_the_database() {
    let w = world().await;
    let (status, info) = send(&w.app, Request::get("/auth/info").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info, json!({ "signups": true, "terms_url": "https://example.com/terms", "privacy_url": "https://example.com/privacy" }));

    let res = send(&w.app, Request::get("/healthz").header(header::ACCEPT, "*/*").body(Body::empty()).unwrap()).await;
    assert_eq!(res.0, StatusCode::OK);

    w.state.store.pool().close().await;
    let res = send(&w.app, Request::get("/healthz").body(Body::empty()).unwrap()).await;
    assert_eq!(res.0, StatusCode::SERVICE_UNAVAILABLE);
}
