//! Leaving: taking your data with you, and deleting your account.
//!
//! - `GET /api/export`: everything the service itself holds about you, as JSON
//! - `DELETE /api/profile`: delete the account and end any subscription
//!
//! Your events and tasks live on your own calendar server, not here, so they
//! are neither exported nor deleted by this.

use axum::{Extension, Json, Router, extract::State, http::StatusCode, routing::get};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tower_sessions::Session;

use crate::{auth::User, error::AppError, state::AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/export", get(export))
        .route("/profile", axum::routing::delete(delete))
}

fn iso(secs: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(secs, 0).map(|t| t.to_rfc3339())
}

async fn export(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
) -> Result<Json<Value>, AppError> {
    let row = state.store.user_by_id(&user.id).await?.ok_or(AppError::Unauthorized)?;
    let settings = state.settings_for(&user.id).await?;
    let account = state.store.account_for(&user.id).await?;
    let shares = state.store.shares_for(&user.id).await?;
    let subscription = state.store.subscription(&user.id).await?;
    Ok(Json(json!({
        "exported_at": Utc::now().to_rfc3339(),
        "note": "This is what the service itself holds. Your events and tasks are on your calendar server, and your payment details are with Paddle.",
        "profile": { "name": row.name, "email": row.email, "created_at": iso(row.created_at) },
        "settings": {
            "timezone": settings.timezone.name(),
            "location": settings.location,
            "shortcuts": settings.shortcuts,
        },
        // The password is deliberately not included.
        "calendar_account": account.map(|a| json!({ "url": a.url, "username": a.username })),
        "share_links": shares.iter().map(|s| json!({
            "calendar": s.calendar, "resource": s.resource, "token": s.token,
        })).collect::<Vec<_>>(),
        "subscription": subscription.map(|s| json!({
            "status": s.status, "ends_at": s.ends_at.and_then(iso),
        })),
    })))
}

async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    session: Session,
) -> Result<StatusCode, AppError> {
    let row = state.store.user_by_id(&user.id).await?.ok_or(AppError::Unauthorized)?;
    if row.is_owner {
        return Err(AppError::Forbidden("the instance owner's account can't be deleted here"));
    }
    // End the subscription first: if Paddle can't be reached, keep the account
    // so nobody is left paying for something they can no longer reach.
    if let (Some(billing), Some(sub)) = (&state.billing, state.store.subscription(&user.id).await?)
        && sub.status != "canceled"
    {
        billing.paddle.cancel_subscription(&sub.subscription_id).await.map_err(|e| {
            tracing::error!(error = format!("{e:#}"), user = %user.id, "cancelling a subscription on account deletion");
            AppError::Upstream("couldn't cancel your subscription with the payment provider; nothing was deleted, try again in a moment".into())
        })?;
    }
    state.forget(&user.id).await;
    state.store.delete_user(&user.id).await?;
    session.flush().await?;
    tracing::info!(user = %user.id, "account deleted");
    Ok(StatusCode::NO_CONTENT)
}
