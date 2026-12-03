//! Paying with Paddle: the free trial, who is locked out, webhooks that unlock
//! and lock again, and the checkout and portal links.

mod common;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use calendar::state::AppState;
use common::{Extra, mock_oidc, send};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as header_is, method, path},
};

const GUEST: &str = "guest-sub";
const SECRET: &str = "pdl_ntfset_test_secret";

fn billing_section(paddle: &str, trial_days: u32) -> String {
    format!(
        r#"[billing]
        api_key = "pdl_sdbx_apikey_test"
        webhook_secret = "{SECRET}"
        price_id = "pri_01test"
        client_token = "test_clienttoken"
        environment = "sandbox"
        trial_days = {trial_days}
        api_url = "{paddle}""#
    )
}

struct World {
    app: Router,
    state: AppState,
    guest: String,
    guest_id: String,
    paddle: MockServer,
    _oidc: MockServer,
    radicale: MockServer,
}

/// A guest signed in, with a calendar connected, and billing on with the given trial.
async fn world(trial_days: u32) -> World {
    let oidc = mock_oidc().await;
    let radicale = common::mock_radicale().await;
    let paddle = MockServer::start().await;
    let billing = billing_section(&paddle.uri(), trial_days);
    let state = common::state_with_extra(
        &oidc.uri(),
        &radicale.uri(),
        &Extra { billing: &billing, security: "allow_private_hosts = true", ..Extra::default() },
    )
    .await;
    let user = state.store.upsert_user(GUEST, Some("Guest"), None, false).await.unwrap();
    state.store.add_account(&user.id, &radicale.uri(), "me", "pw").await.unwrap();
    let app = calendar::app(state.clone());
    let (status, cookie) = common::login(&app, &oidc, GUEST).await;
    assert_eq!(status, 303);
    World { app, state, guest: cookie.unwrap(), guest_id: user.id, paddle, _oidc: oidc, radicale }
}

impl World {
    async fn get(&self, uri: &str) -> (StatusCode, Value) {
        let req = Request::get(uri).header(header::COOKIE, &self.guest).body(Body::empty()).unwrap();
        send(&self.app, req).await
    }

    async fn post(&self, uri: &str) -> (StatusCode, Value) {
        let req = common::json_req("POST", uri, &self.guest)
            .header("x-requested-with", "test")
            .body(Body::from("{}"))
            .unwrap();
        send(&self.app, req).await
    }

    /// Deliver a webhook the way Paddle does: no cookie, no CSRF header, a signature.
    async fn webhook(&self, body: &Value, secret: &str, ts_offset: i64) -> StatusCode {
        let body = body.to_string();
        let req = Request::post("/webhooks/paddle")
            .header("paddle-signature", sign(secret, &body, chrono::Utc::now().timestamp() + ts_offset))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap();
        send(&self.app, req).await.0
    }

    async fn deliver(&self, event: &Value) {
        assert_eq!(self.webhook(event, SECRET, 0).await, StatusCode::OK);
    }
}

fn sign(secret: &str, body: &str, ts: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{ts}:{body}").as_bytes());
    let hex: String = mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
    format!("ts={ts};h1={hex}")
}

fn subscription_event(kind: &str, at: &str, user_id: Option<&str>, status: &str, scheduled: Option<&str>) -> Value {
    json!({
        "event_id": format!("evt_{kind}_{at}"),
        "event_type": kind,
        "occurred_at": at,
        "data": {
            "id": "sub_01test",
            "status": status,
            "customer_id": "ctm_01test",
            "custom_data": user_id.map(|u| json!({ "user_id": u })),
            "scheduled_change": scheduled.map(|t| json!({ "action": "cancel", "effective_at": t })),
        }
    })
}

#[tokio::test]
async fn new_people_get_a_trial_and_then_are_locked_out() {
    let w = world(14).await;
    // On the trial: the app works, and /api/billing says so.
    let (status, _) = w.get("/api/calendars").await;
    assert_ne!(status, StatusCode::PAYMENT_REQUIRED);
    let (_, billing) = w.get("/api/billing").await;
    assert_eq!(billing["access"], "trial");
    assert_eq!(billing["enabled"], true);
    assert_eq!(billing["client_token"], "test_clienttoken");
    assert_eq!(billing["sandbox"], true);

    // Backdate their sign-up past the trial.
    sqlx_set_created(&w, 20).await;
    let (status, body) = w.get("/api/calendars").await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    // ...but the things needed to pay and to leave still work.
    assert_eq!(w.get("/api/me").await.0, StatusCode::OK);
    assert_eq!(w.get("/api/billing").await.1["access"], "locked");
    assert_eq!(w.get("/api/account").await.0, StatusCode::OK);
}

async fn sqlx_set_created(w: &World, days_ago: i64) {
    let then = chrono::Utc::now().timestamp() - days_ago * 86_400;
    sqlx::query("UPDATE users SET created_at = $1 WHERE id = $2")
        .bind(then)
        .bind(&w.guest_id)
        .execute(w.state.store.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn the_owner_and_unbilled_servers_are_never_locked() {
    // Owner on a billed server, trial long over.
    let w = world(0).await;
    let owner = w.state.store.upsert_user(common::ALLOWED_SUB, None, None, true).await.unwrap();
    assert!(w.state.access(&owner).await.unwrap().allowed());
    assert_eq!(w.state.access(&owner).await.unwrap(), calendar::billing::Access::Free);

    // A server with no [billing] charges nobody.
    let oidc = mock_oidc().await;
    let radicale = common::mock_radicale().await;
    let state = common::state(&oidc.uri(), &radicale.uri()).await;
    let guest = state.store.upsert_user(GUEST, None, None, false).await.unwrap();
    assert_eq!(state.access(&guest).await.unwrap(), calendar::billing::Access::Free);
}

#[tokio::test]
async fn webhooks_must_be_signed_by_paddle() {
    let w = world(0).await;
    let event = subscription_event("subscription.created", "2026-01-01T00:00:00Z", Some(&w.guest_id), "active", None);

    assert_eq!(w.webhook(&event, "someone-elses-secret", 0).await, StatusCode::BAD_REQUEST);
    assert_eq!(w.webhook(&event, SECRET, -3600).await, StatusCode::BAD_REQUEST, "stale timestamp");
    let unsigned = Request::post("/webhooks/paddle").body(Body::from(event.to_string())).unwrap();
    assert_eq!(send(&w.app, unsigned).await.0, StatusCode::BAD_REQUEST);
    assert!(w.state.store.subscription(&w.guest_id).await.unwrap().is_none(), "nothing was stored");

    assert_eq!(w.webhook(&event, SECRET, 0).await, StatusCode::OK);
    assert!(w.state.store.subscription(&w.guest_id).await.unwrap().is_some());
}

#[tokio::test]
async fn a_subscription_unlocks_and_a_cancellation_locks_again() {
    let w = world(0).await;
    assert_eq!(w.get("/api/calendars").await.0, StatusCode::PAYMENT_REQUIRED);

    w.deliver(&subscription_event("subscription.created", "2026-01-01T00:00:00Z", Some(&w.guest_id), "active", None)).await;
    assert_ne!(w.get("/api/calendars").await.0, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(w.get("/api/billing").await.1["access"], "subscribed");

    // Cancelling at the end of the period: still active until Paddle says otherwise.
    w.deliver(&subscription_event("subscription.updated", "2026-02-01T00:00:00Z", None, "active", Some("2026-03-01T00:00:00Z"))).await;
    let (_, billing) = w.get("/api/billing").await;
    assert_eq!(billing["access"], "subscribed");
    assert_eq!(billing["until"], 1_772_323_200); // 2026-03-01
    assert_ne!(w.get("/api/calendars").await.0, StatusCode::PAYMENT_REQUIRED);

    // Payment trouble keeps access (Paddle retries the card).
    w.deliver(&subscription_event("subscription.past_due", "2026-03-02T00:00:00Z", None, "past_due", None)).await;
    assert_eq!(w.get("/api/billing").await.1["status"], "past_due");
    assert_ne!(w.get("/api/calendars").await.0, StatusCode::PAYMENT_REQUIRED);

    w.deliver(&subscription_event("subscription.canceled", "2026-03-10T00:00:00Z", None, "canceled", None)).await;
    assert_eq!(w.get("/api/calendars").await.0, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(w.get("/api/billing").await.1["access"], "locked");

    w.deliver(&subscription_event("subscription.paused", "2026-03-11T00:00:00Z", None, "paused", None)).await;
    assert_eq!(w.get("/api/calendars").await.0, StatusCode::PAYMENT_REQUIRED);
}

#[tokio::test]
async fn late_and_repeated_events_do_not_undo_newer_ones() {
    let w = world(0).await;
    let created = subscription_event("subscription.created", "2026-01-01T00:00:00Z", Some(&w.guest_id), "active", None);
    let canceled = subscription_event("subscription.canceled", "2026-02-01T00:00:00Z", None, "canceled", None);
    w.deliver(&created).await;
    w.deliver(&canceled).await;
    // Paddle retries the first one after the second arrived.
    w.deliver(&created).await;
    assert_eq!(w.state.store.subscription(&w.guest_id).await.unwrap().unwrap().status, "canceled");
    // And repeating the newest is harmless.
    w.deliver(&canceled).await;
    assert_eq!(w.state.store.subscription(&w.guest_id).await.unwrap().unwrap().status, "canceled");
}

#[tokio::test]
async fn events_for_strangers_and_other_topics_are_accepted_and_ignored() {
    let w = world(0).await;
    // A subscription tagged with nobody we know, from a customer we've never seen.
    w.deliver(&subscription_event("subscription.created", "2026-01-01T00:00:00Z", Some("no-such-user"), "active", None)).await;
    w.deliver(&json!({
        "event_id": "evt_x", "event_type": "transaction.completed",
        "occurred_at": "2026-01-01T00:00:00Z", "data": { "id": "txn_1" }
    }))
    .await;
    assert!(w.state.store.subscription(&w.guest_id).await.unwrap().is_none());
    assert_eq!(w.get("/api/calendars").await.0, StatusCode::PAYMENT_REQUIRED);

    // Garbage that is validly signed is an error Paddle should retry, not a silent 200.
    let status = w.webhook(&json!({"event_type": "subscription.created"}), SECRET, 0).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn checkout_creates_a_tagged_transaction_and_returns_its_link() {
    let w = world(0).await;
    Mock::given(method("POST"))
        .and(path("/transactions"))
        .and(header_is("Authorization", "Bearer pdl_sdbx_apikey_test"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "data": { "id": "txn_01", "checkout": { "url": "https://calendar.example.com/?_ptxn=txn_01" } }
        })))
        .expect(1)
        .mount(&w.paddle)
        .await;

    let (status, body) = w.post("/api/billing/checkout").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["url"], "https://calendar.example.com/?_ptxn=txn_01");

    let sent: Value = serde_json::from_slice(&w.paddle.received_requests().await.unwrap()[0].body).unwrap();
    assert_eq!(sent["items"][0]["price_id"], "pri_01test");
    assert_eq!(sent["custom_data"]["user_id"], w.guest_id);

    // Someone who already pays can't start a second subscription.
    w.deliver(&subscription_event("subscription.created", "2026-01-01T00:00:00Z", Some(&w.guest_id), "active", None)).await;
    assert_eq!(w.post("/api/billing/checkout").await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_failing_paddle_is_a_clear_error_that_leaks_nothing() {
    let w = world(0).await;
    Mock::given(method("POST"))
        .and(path("/transactions"))
        .respond_with(ResponseTemplate::new(403).set_body_string("forbidden: key pdl_sdbx_apikey_test"))
        .mount(&w.paddle)
        .await;
    let (status, body) = w.post("/api/billing/checkout").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(!body.to_string().contains("pdl_"), "{body}");
}

#[tokio::test]
async fn the_portal_link_needs_a_subscription() {
    let w = world(0).await;
    assert_eq!(w.post("/api/billing/portal").await.0, StatusCode::BAD_REQUEST);

    w.deliver(&subscription_event("subscription.created", "2026-01-01T00:00:00Z", Some(&w.guest_id), "active", None)).await;
    Mock::given(method("POST"))
        .and(path("/customers/ctm_01test/portal-sessions"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "data": { "urls": { "general": { "overview": "https://portal.example/overview" } } }
        })))
        .mount(&w.paddle)
        .await;
    let (status, body) = w.post("/api/billing/portal").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["url"], "https://portal.example/overview");
}

#[tokio::test]
async fn the_first_run_wizard_saves_settings() {
    let w = world(14).await;
    let _ = &w.radicale;
    assert_eq!(w.get("/api/me").await.1["onboarded"], false);

    let put = |body: Value| {
        common::json_req("PUT", "/api/settings", &w.guest)
            .header("x-requested-with", "test")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let (status, _) = send(&w.app, put(json!({ "timezone": "Not/AZone" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(&w.app, put(json!({ "timezone": "Europe/London", "location": { "latitude": 91.0, "longitude": 0.0 } }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(w.get("/api/me").await.1["onboarded"], false, "nothing saved by the failures");

    let (status, _) = send(
        &w.app,
        put(json!({ "timezone": "Europe/London", "location": { "latitude": 51.5, "longitude": -0.1 } })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, me) = w.get("/api/me").await;
    assert_eq!(me["onboarded"], true);
    assert_eq!(me["timezone"], "Europe/London");
    assert_eq!(me["location"]["latitude"], 51.5);
}
