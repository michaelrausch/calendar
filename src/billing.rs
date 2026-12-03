//! Charging for the service with Paddle (Billing).
//!
//! Paddle is the merchant of record: it takes the payment, handles VAT, and
//! runs the customer portal for changing cards or cancelling. This module only
//! needs three things from it:
//!
//! - a **checkout**: we create a transaction for our price, tagged with the
//!   user's id, and send the browser to its `checkout.url` (our own page, where
//!   Paddle.js opens the payment form);
//! - **webhooks**: Paddle tells us when a subscription is created or changes;
//!   we keep its status in the `subscriptions` table ([`apply_event`]);
//! - the **portal**: a short-lived link to Paddle's page for managing a plan.
//!
//! Who may use the app is decided by [`Access`]: the owner and everyone on an
//! instance without `[billing]` are never charged; others get a free trial from
//! sign-up, then need an active subscription.

use std::time::Duration;

use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use url::Url;

use crate::{
    config::BillingConfig,
    store::{Store, SubscriptionRow, UserRow},
};

/// What a person may do right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// Not charged: the owner, or an instance without billing.
    Free,
    /// On the free trial, which ends at this unix time.
    Trial { ends_at: i64 },
    /// Has a subscription in good standing (`past_due` still counts: Paddle is
    /// retrying the card, and the app nags them to fix it).
    Subscribed { status: String, ends_at: Option<i64> },
    /// The trial is over, or the subscription is paused or cancelled.
    Locked,
}

impl Access {
    pub fn allowed(&self) -> bool {
        !matches!(self, Access::Locked)
    }
}

/// Work out someone's access from what we know about them.
pub fn access_for(
    billing: Option<&BillingConfig>,
    user: &UserRow,
    subscription: Option<&SubscriptionRow>,
    now: i64,
) -> Access {
    let Some(billing) = billing else { return Access::Free };
    if user.is_owner {
        return Access::Free;
    }
    if let Some(s) = subscription {
        return match s.status.as_str() {
            "active" | "trialing" | "past_due" => Access::Subscribed {
                status: s.status.clone(),
                ends_at: s.ends_at,
            },
            // Paddle keeps a subscription `active` until a scheduled
            // cancellation takes effect, so these mean access has ended.
            _ => Access::Locked,
        };
    }
    let ends_at = user.created_at + i64::from(billing.trial_days) * 86_400;
    if now < ends_at { Access::Trial { ends_at } } else { Access::Locked }
}

/// Billing as configured: the settings and a client for Paddle's API.
pub struct Billing {
    pub config: BillingConfig,
    pub paddle: Paddle,
}

impl Billing {
    pub fn new(config: &BillingConfig) -> anyhow::Result<Self> {
        Ok(Self { config: config.clone(), paddle: Paddle::new(config)? })
    }
}

/// Talks to Paddle's API.
pub struct Paddle {
    http: reqwest::Client,
    api_url: Url,
    api_key: String,
    price_id: String,
}

impl Paddle {
    pub fn new(config: &BillingConfig) -> anyhow::Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            api_url: config.api_url.clone(),
            api_key: config.api_key.clone(),
            price_id: config.price_id.clone(),
        })
    }

    async fn call(&self, path: &str, body: Value) -> anyhow::Result<Value> {
        let res = self
            .http
            .post(self.api_url.join(path)?)
            .bearer_auth(&self.api_key)
            .header("Paddle-Version", "1")
            .json(&body)
            .send()
            .await
            .context("contacting Paddle")?;
        let status = res.status();
        let text = res.text().await.context("reading Paddle's reply")?;
        if !status.is_success() {
            // Paddle's error bodies describe the problem and hold no secrets.
            bail!("Paddle answered {status}: {}", text.chars().take(500).collect::<String>());
        }
        serde_json::from_str(&text).context("Paddle's reply wasn't JSON")
    }

    /// A transaction for the plan, tagged with `user_id` so the webhook can
    /// tell whose it is. Returns the URL that opens its checkout.
    pub async fn checkout_url(&self, user_id: &str, customer_id: Option<&str>) -> anyhow::Result<String> {
        let mut body = json!({
            "items": [{ "price_id": self.price_id, "quantity": 1 }],
            "custom_data": { "user_id": user_id },
        });
        if let Some(c) = customer_id {
            body["customer_id"] = json!(c);
        }
        let reply = self.call("transactions", body).await?;
        reply["data"]["checkout"]["url"]
            .as_str()
            .map(str::to_owned)
            .context("Paddle returned no checkout URL; set a default payment link in Paddle (Checkout settings)")
    }

    /// End a subscription now (the person deleted their account).
    pub async fn cancel_subscription(&self, subscription_id: &str) -> anyhow::Result<()> {
        self.call(
            &format!("subscriptions/{subscription_id}/cancel"),
            json!({ "effective_from": "immediately" }),
        )
        .await
        .map(drop)
    }

    /// A temporary link to Paddle's customer portal.
    pub async fn portal_url(&self, customer_id: &str, subscription_id: &str) -> anyhow::Result<String> {
        let reply = self
            .call(
                &format!("customers/{customer_id}/portal-sessions"),
                json!({ "subscription_ids": [subscription_id] }),
            )
            .await?;
        reply["data"]["urls"]["general"]["overview"]
            .as_str()
            .map(str::to_owned)
            .context("Paddle returned no portal link")
    }
}

/// How far a webhook's timestamp may be from now. Paddle's own SDKs use five seconds.
const TOLERANCE_SECS: i64 = 300;

/// Check a webhook's `Paddle-Signature` header (`ts=…;h1=…`): the signature is
/// the hex HMAC-SHA256 of `"{ts}:{raw body}"` under the destination's secret.
pub fn verify_signature(secret: &str, header: &str, body: &[u8], now: i64) -> bool {
    let mut ts = None;
    let mut signatures = Vec::new();
    for part in header.split(';') {
        match part.trim().split_once('=') {
            Some(("ts", v)) => ts = Some(v),
            Some(("h1", v)) => signatures.push(v),
            _ => {}
        }
    }
    let Some(ts) = ts else { return false };
    match ts.parse::<i64>() {
        Ok(t) if (now - t).abs() <= TOLERANCE_SECS => {}
        _ => return false,
    }
    signatures.into_iter().filter_map(from_hex).any(|sig| {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
        mac.update(ts.as_bytes());
        mac.update(b":");
        mac.update(body);
        // Constant-time comparison.
        mac.verify_slice(&sig).is_ok()
    })
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[derive(Deserialize)]
struct Event {
    event_type: String,
    occurred_at: String,
    data: Value,
}

/// What came of a webhook.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    /// Stored.
    Saved,
    /// Not about subscriptions, or older than what we hold.
    Ignored,
    /// A subscription for nobody we know. Nothing to retry for.
    UnknownUser,
}

/// Apply a verified webhook body. Only `subscription.*` events matter: each
/// carries the whole subscription, so renewals, plan changes, pauses and
/// cancellations are all just "store the new status".
pub async fn apply_event(store: &Store, body: &[u8]) -> anyhow::Result<Applied> {
    let event: Event = serde_json::from_slice(body).context("not a Paddle event")?;
    if !event.event_type.starts_with("subscription.") {
        return Ok(Applied::Ignored);
    }
    let occurred_at = DateTime::parse_from_rfc3339(&event.occurred_at)
        .context("bad occurred_at")?
        .with_timezone(&Utc)
        .timestamp_micros();
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let (Some(subscription_id), Some(customer_id), Some(status)) = (
        text(&event.data["id"]),
        text(&event.data["customer_id"]),
        text(&event.data["status"]),
    ) else {
        bail!("a subscription event is missing its id, customer or status");
    };

    // Whose is it? We tag the transaction with the user's id, and Paddle copies
    // that onto the subscription; failing that, a customer we've seen before.
    let tagged = text(&event.data["custom_data"]["user_id"]);
    let user_id = match tagged {
        Some(id) if store.user_by_id(&id).await?.is_some() => Some(id),
        _ => store.user_for_customer(&customer_id).await?,
    };
    let Some(user_id) = user_id else {
        tracing::warn!(%subscription_id, "a subscription event for an unknown user");
        return Ok(Applied::UnknownUser);
    };

    let ends_at = event.data["scheduled_change"]["effective_at"]
        .as_str()
        .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
        .map(|t| t.timestamp());
    let saved = store
        .save_subscription(&SubscriptionRow {
            user_id,
            customer_id,
            subscription_id,
            status,
            ends_at,
            occurred_at,
        })
        .await?;
    Ok(if saved { Applied::Saved } else { Applied::Ignored })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(secret: &str, ts: i64, body: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}:{body}").as_bytes());
        mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn signatures_are_checked() {
        let (now, body) = (1_700_000_000, r#"{"a":1}"#);
        let good = sign("s3cret", now, body);
        let ok = |secret: &str, header: &str, body: &str| verify_signature(secret, header, body.as_bytes(), now);

        assert!(ok("s3cret", &format!("ts={now};h1={good}"), body));
        assert!(ok("s3cret", &format!("ts={now};h1=00ff;h1={good}"), body), "any h1 may match");
        assert!(!ok("other", &format!("ts={now};h1={good}"), body));
        assert!(!ok("s3cret", &format!("ts={now};h1={good}"), r#"{"a":2}"#), "tampered body");
        assert!(!ok("s3cret", &format!("ts={};h1={good}", now - 10_000), body), "wrong timestamp for the signature");
        let old = sign("s3cret", now - 10_000, body);
        assert!(!ok("s3cret", &format!("ts={};h1={old}", now - 10_000), body), "too old to accept");
        for junk in ["", "ts=abc;h1=00", "h1=00", &format!("ts={now}"), &format!("ts={now};h1=zz"), &format!("ts={now};h1=abc")] {
            assert!(!ok("s3cret", junk, body), "{junk:?}");
        }
    }

    #[test]
    fn access_follows_status_and_trial() {
        let cfg = BillingConfig {
            api_key: String::new(),
            webhook_secret: String::new(),
            price_id: "pri_x".into(),
            client_token: String::new(),
            sandbox: true,
            trial_days: 10,
            api_url: Url::parse("http://localhost/").unwrap(),
        };
        let user = |owner| UserRow { id: "u".into(), sub: "s".into(), email: None, name: None, is_owner: owner, created_at: 1000 };
        let sub = |status: &str| SubscriptionRow {
            user_id: "u".into(),
            customer_id: "c".into(),
            subscription_id: "s".into(),
            status: status.into(),
            ends_at: None,
            occurred_at: 0,
        };
        let day = 86_400;
        let at = |u: &UserRow, s: Option<&SubscriptionRow>, now| access_for(Some(&cfg), u, s, now);

        assert_eq!(at(&user(false), None, 1000 + 9 * day), Access::Trial { ends_at: 1000 + 10 * day });
        assert_eq!(at(&user(false), None, 1000 + 10 * day), Access::Locked);
        assert_eq!(at(&user(true), None, 1000 + 99 * day), Access::Free);
        assert_eq!(access_for(None, &user(false), None, 1000 + 99 * day), Access::Free);
        for ok in ["active", "trialing", "past_due"] {
            assert!(at(&user(false), Some(&sub(ok)), 1000 + 99 * day).allowed(), "{ok}");
        }
        for no in ["paused", "canceled", "mystery"] {
            assert!(!at(&user(false), Some(&sub(no)), 1000).allowed(), "{no} locks even during the trial");
        }
    }
}
