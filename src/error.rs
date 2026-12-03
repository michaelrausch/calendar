use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::caldav;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("not authenticated")]
    Unauthorized,
    #[error("{0}")]
    Forbidden(&'static str),
    #[error("{0}")]
    BadRequest(String),
    /// The person (or the owner, for the Signal bot and share pages) has no
    /// usable calendar account yet.
    #[error("{0}")]
    NotConnected(String),
    /// Too many requests of some kind from this person.
    #[error("{0}")]
    TooManyRequests(String),
    /// The free trial is over and there's no subscription.
    #[error("{0}")]
    PaymentRequired(&'static str),
    #[error("send the item's etag in an If-Match header")]
    PreconditionRequired,
    /// An outside service (not the calendar server) failed; the message says which.
    #[error("{0}")]
    Upstream(String),
    #[error(transparent)]
    CalDav(#[from] caldav::Error),
    #[error(transparent)]
    Session(#[from] tower_sessions::session::Error),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<crate::edit::EditError> for AppError {
    fn from(e: crate::edit::EditError) -> Self {
        AppError::BadRequest(e.0)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message) = match &self {
            AppError::Unauthorized => (StatusCode::UNAUTHORIZED, self.to_string()),
            AppError::Forbidden(_) => (StatusCode::FORBIDDEN, self.to_string()),
            AppError::BadRequest(_) => (StatusCode::BAD_REQUEST, self.to_string()),
            AppError::NotConnected(_) => (StatusCode::CONFLICT, self.to_string()),
            AppError::TooManyRequests(_) => (StatusCode::TOO_MANY_REQUESTS, self.to_string()),
            AppError::PaymentRequired(_) => (StatusCode::PAYMENT_REQUIRED, self.to_string()),
            AppError::PreconditionRequired => (StatusCode::PRECONDITION_REQUIRED, self.to_string()),
            AppError::Upstream(_) => (StatusCode::BAD_GATEWAY, self.to_string()),
            AppError::CalDav(caldav::Error::NotFound) => {
                (StatusCode::NOT_FOUND, "not found".into())
            }
            AppError::CalDav(caldav::Error::Refused(why)) => (StatusCode::BAD_REQUEST, why.clone()),
            AppError::CalDav(caldav::Error::PreconditionFailed) => (
                StatusCode::CONFLICT,
                "the item was changed elsewhere; reload and try again".into(),
            ),
            AppError::CalDav(e) => {
                tracing::error!(error = %e, "calendar server error");
                (StatusCode::BAD_GATEWAY, "calendar server error".into())
            }
            AppError::Session(e) => {
                tracing::error!(error = %e, "session error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
            AppError::Internal(e) => {
                tracing::error!(error = format!("{e:#}"), "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}
