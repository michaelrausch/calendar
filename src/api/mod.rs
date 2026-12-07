//! The JSON API under `/api` (only for the logged-in user).
//!
//! - [`read`]: who you are, calendars, events and tasks
//! - [`write`]: creating, editing, sharing and deleting them
//! - `/ai`: the optional AI features ([`crate::ai`])

pub(crate) mod read;
pub(crate) mod write;

use axum::{
    Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};

use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(read::router())
        .route("/weather", get(crate::weather::weather))
        .nest("/ai", crate::ai::router())
        .merge(write::router())
}

/// Answers 404 for every `/todos` route when tasks are turned off.
pub async fn require_tasks(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let is_todos = path == "/todos" || path.starts_with("/todos/");
    if is_todos && !state.tasks {
        return StatusCode::NOT_FOUND.into_response();
    }
    next.run(req).await
}
