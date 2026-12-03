//! Subscribing and managing a plan.
//!
//! - `GET /api/billing`: where the person stands (free, trial, subscribed, locked)
//! - `POST /api/billing/checkout`: the URL that opens Paddle's payment form
//! - `POST /api/billing/portal`: the URL of Paddle's page for cards, invoices and cancelling
//! - `POST /webhooks/paddle`: Paddle's notifications (public; checked by signature)
//!
//! None of these need an active plan, so a locked-out person can still pay.

use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::Utc;
use serde::Serialize;

use crate::{
    auth::User,
    billing::{self, Access, Billing},
    error::AppError,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/billing", get(show))
        .route("/billing/checkout", post(checkout))
        .route("/billing/portal", post(portal))
}

/// Public routes, mounted outside `/api`.
pub fn webhook_router() -> Router<AppState> {
    Router::new().route("/webhooks/paddle", post(webhook))
}

#[derive(Serialize)]
struct Status {
    enabled: bool,
    /// `free`, `trial`, `subscribed` or `locked`.
    access: &'static str,
    /// When the trial ends or a scheduled cancellation takes effect (unix seconds).
    until: Option<i64>,
    /// Paddle's subscription status, e.g. `past_due` (the app asks them to fix their card).
    status: Option<String>,
    /// What Paddle.js needs to open the payment form.
    client_token: Option<String>,
    sandbox: bool,
}

async fn show(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
) -> Result<Json<Status>, AppError> {
    let row = state.store.user_by_id(&user.id).await?.ok_or(AppError::Unauthorized)?;
    let access = state.access(&row).await?;
    let (access, until, status) = match access {
        Access::Free => ("free", None, None),
        Access::Trial { ends_at } => ("trial", Some(ends_at), None),
        Access::Subscribed { status, ends_at } => ("subscribed", ends_at, Some(status)),
        Access::Locked => ("locked", None, None),
    };
    Ok(Json(Status {
        enabled: state.billing.is_some(),
        access,
        until,
        status,
        client_token: state.billing.as_ref().map(|b| b.config.client_token.clone()),
        sandbox: state.billing.as_ref().is_some_and(|b| b.config.sandbox),
    }))
}

#[derive(Serialize)]
struct Link {
    url: String,
}

fn billing(state: &AppState) -> Result<&Billing, AppError> {
    state
        .billing
        .as_ref()
        .ok_or_else(|| AppError::BadRequest("this server doesn't charge for accounts".into()))
}

fn upstream(e: anyhow::Error) -> AppError {
    tracing::error!(error = format!("{e:#}"), "Paddle request failed");
    AppError::Upstream("couldn't reach the payment provider; try again in a moment".into())
}

async fn checkout(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
) -> Result<Json<Link>, AppError> {
    let billing = billing(&state)?;
    let row = state.store.user_by_id(&user.id).await?.ok_or(AppError::Unauthorized)?;
    let subscription = state.store.subscription(&user.id).await?;
    if matches!(state.access(&row).await?, Access::Subscribed { .. }) {
        return Err(AppError::BadRequest("you already have a subscription".into()));
    }
    let customer = subscription.as_ref().map(|s| s.customer_id.as_str());
    let url = billing.paddle.checkout_url(&user.id, customer).await.map_err(upstream)?;
    Ok(Json(Link { url }))
}

async fn portal(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
) -> Result<Json<Link>, AppError> {
    let billing = billing(&state)?;
    let sub = state
        .store
        .subscription(&user.id)
        .await?
        .ok_or_else(|| AppError::BadRequest("there is no subscription to manage".into()))?;
    let url = billing
        .paddle
        .portal_url(&sub.customer_id, &sub.subscription_id)
        .await
        .map_err(upstream)?;
    Ok(Json(Link { url }))
}

/// Paddle retries anything but a 200, so: 200 once handled (or when there is
/// nothing to handle), 4xx for a request that isn't from Paddle, 5xx to be retried.
async fn webhook(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> StatusCode {
    let Some(billing) = &state.billing else { return StatusCode::NOT_FOUND };
    let signed = headers
        .get("paddle-signature")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|sig| {
            billing::verify_signature(&billing.config.webhook_secret, sig, &body, Utc::now().timestamp())
        });
    if !signed {
        return StatusCode::BAD_REQUEST;
    }
    match billing::apply_event(&state.store, &body).await {
        Ok(_) => StatusCode::OK,
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "handling a Paddle webhook");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}
