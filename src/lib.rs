pub mod ai;
pub mod api;
mod assets;
pub mod auth;
pub mod billing;
pub mod caldav;
pub mod config;
pub mod edit;
pub mod error;
pub mod events;
pub mod ical;
pub mod limits;
pub mod model;
pub mod recurrence;
pub mod secrets;
pub mod share;
pub mod signal;
pub mod state;
pub mod store;
#[cfg(test)]
mod test_util;
pub mod todos;
pub mod weather;

use axum::{
    Router,
    http::{HeaderName, HeaderValue, header},
    middleware::from_fn,
    routing::get,
};
use tower_http::{set_header::SetResponseHeaderLayer, trace::TraceLayer};
use tower_sessions::{
    Expiry, SessionManagerLayer,
    cookie::{SameSite, time::Duration},
};
use tower_sessions_sqlx_store::SqliteStore;

use crate::state::AppState;

pub fn app(state: AppState) -> Router {
    let sessions = SessionManagerLayer::new(SqliteStore::new(state.store.pool().clone()))
        .with_name("calendar_session")
        .with_secure(state.secure_cookies)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_expiry(Expiry::OnInactivity(Duration::days(30)));

    let api = api::router().route_layer(from_fn(auth::require_user));

    Router::new()
        .nest("/api", api)
        .merge(auth::router())
        // Public: Paddle's notifications, checked by signature rather than session.
        .merge(api::billing::webhook_router())
        // Public: anyone with a share link may see that one event.
        .merge(share::router())
        .route("/healthz", get(healthz))
        .fallback(assets::serve)
        .layer(from_fn(auth::require_csrf_header))
        .layer(sessions)
        .layer(security_header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(security_header(header::REFERRER_POLICY, "same-origin"))
        .layer(security_header(header::X_FRAME_OPTIONS, "DENY"))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Up, and able to reach its database; load balancers and uptime monitors use this.
async fn healthz(axum::extract::State(state): axum::extract::State<AppState>) -> (axum::http::StatusCode, &'static str) {
    match sqlx::query("SELECT 1").execute(state.store.pool()).await {
        Ok(_) => (axum::http::StatusCode::OK, "ok"),
        Err(e) => {
            tracing::error!(error = %e, "health check: database unreachable");
            (axum::http::StatusCode::SERVICE_UNAVAILABLE, "database unavailable")
        }
    }
}

fn security_header(name: HeaderName, value: &'static str) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value))
}
