//! The JSON API under `/api` (only for the logged-in user).
//!
//! - [`read`]: who you are, calendars, events and tasks
//! - [`write`]: creating, editing, sharing and deleting them

mod read;
mod write;

use axum::{Router, routing::get};

use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(read::router())
        .route("/weather", get(crate::weather::weather))
        .merge(write::router())
}
