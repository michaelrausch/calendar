//! The JSON API under `/api` (only for the logged-in user).
//!
//! - [`read`]: who you are, calendars, events and tasks
//! - [`write`]: creating, editing, sharing and deleting them
//! - `/ai`: the optional AI features ([`crate::ai`])

pub(crate) mod account;
pub(crate) mod billing;
pub(crate) mod profile;
pub(crate) mod read;
pub(crate) mod settings;
pub(crate) mod write;

use axum::{Router, routing::get};

use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(read::router())
        .merge(account::router())
        .merge(billing::router())
        .merge(settings::router())
        .merge(profile::router())
        .route("/weather", get(crate::weather::weather))
        .nest("/ai", crate::ai::router())
        .merge(write::router())
}
