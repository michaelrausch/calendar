//! `PUT /api/settings`: the choices made in the first-run wizard (and later):
//! time zone and, optionally, where you are (for sunrise and sunset).

use axum::{Extension, Json, Router, extract::State, http::StatusCode, routing::put};
use chrono_tz::Tz;
use serde::Deserialize;

use crate::{
    auth::User,
    config::Location,
    error::AppError,
    state::AppState,
    store::Settings,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/settings", put(save))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    /// An IANA name, e.g. `Pacific/Auckland`.
    timezone: String,
    location: Option<Location>,
}

async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    Json(body): Json<Body>,
) -> Result<StatusCode, AppError> {
    let timezone: Tz = body
        .timezone
        .parse()
        .map_err(|_| AppError::BadRequest(format!("{:?} isn't a known time zone", body.timezone)))?;
    if let Some(l) = body.location
        && !(l.latitude.is_finite()
            && l.longitude.is_finite()
            && l.latitude.abs() <= 90.0
            && l.longitude.abs() <= 180.0)
    {
        return Err(AppError::BadRequest("that location isn't on Earth".into()));
    }
    // Shortcuts aren't part of this form; keep whatever they have.
    let current = state.settings_for(&user.id).await?;
    state
        .store
        .save_settings(
            &user.id,
            &Settings { timezone, location: body.location, shortcuts: current.shortcuts },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
