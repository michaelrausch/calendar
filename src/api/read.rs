use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::{TimeDelta, Utc};
use futures::future::try_join_all;
use serde::{Deserialize, Serialize};

use crate::{
    auth::User,
    caldav::{Calendar, CalendarObject, ComponentKind},
    error::AppError,
    events::{self, Occurrence},
    ical,
    model::{Local, ObjectRef, Range},
    state::{AppState, UserState},
    todos::{self, Todo},
};

/// Longest window `/api/events` will expand in one request.
const MAX_RANGE_DAYS: i64 = 400;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/me", get(me))
        .route("/calendars", get(calendars))
        .route("/events", get(list_events))
        .route("/todos", get(list_todos))
}

#[derive(Serialize)]
struct Me {
    name: Option<String>,
    email: Option<String>,
    timezone: String,
    /// For sunrise/sunset in the UI.
    location: Option<crate::config::Location>,
    /// Quick links for the Today view.
    shortcuts: Vec<crate::config::Shortcut>,
    /// Whether the AI features are configured.
    ai: bool,
    /// Whether they have a calendar account; without one everything else is a 409.
    connected: bool,
    /// Whether they've been through the first-run questions (saved settings).
    onboarded: bool,
}

// Takes the app state, not the user's: it has to work before an account is connected.
async fn me(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
) -> Result<Json<Me>, AppError> {
    let saved = state.store.settings(&user.id).await?;
    let onboarded = saved.is_some();
    let settings = state.settings_for(&user.id).await?;
    Ok(Json(Me {
        name: user.name,
        email: user.email,
        timezone: settings.timezone.name().to_owned(),
        location: settings.location,
        shortcuts: settings.shortcuts,
        ai: state.ai.is_some(),
        connected: state.store.account_for(&user.id).await?.is_some(),
        onboarded,
    }))
}

async fn calendars(state: UserState) -> Result<Json<Vec<Calendar>>, AppError> {
    Ok(Json(state.caldav.list_calendars().await?))
}

#[derive(Deserialize)]
struct EventsQuery {
    /// Local time in the configured zone: `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM[:SS]`.
    start: String,
    end: String,
    /// Comma-separated calendar ids; default: every calendar that holds events.
    calendars: Option<String>,
}

async fn list_events(
    state: UserState,
    Query(q): Query<EventsQuery>,
) -> Result<Json<Vec<Occurrence>>, AppError> {
    Ok(Json(load_events(&state, &q.start, &q.end, q.calendars).await?))
}

/// Occurrences between two local times (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM[:SS]`)
/// in the given calendars (comma-separated; default: all that hold events),
/// with repeating events expanded, sorted by start.
pub(crate) async fn load_events(
    state: &UserState,
    start: &str,
    end: &str,
    calendars: Option<String>,
) -> Result<Vec<Occurrence>, AppError> {
    let display = state.timezone;
    let parse = |name: &str, v: &str| {
        Local::parse(v).map(|l| l.instant(display)).ok_or_else(|| {
            AppError::BadRequest(format!("{name} must be YYYY-MM-DD or YYYY-MM-DDTHH:MM"))
        })
    };
    let range = Range {
        start: parse("start", start)?,
        end: parse("end", end)?,
    };
    if range.end <= range.start {
        return Err(AppError::BadRequest("end must be after start".into()));
    }
    if range.end - range.start > TimeDelta::days(MAX_RANGE_DAYS) {
        return Err(AppError::BadRequest(format!(
            "range is limited to {MAX_RANGE_DAYS} days"
        )));
    }

    // Ask the server with some slack (floating/all-day events are compared in
    // UTC there), then filter precisely while expanding.
    let padded = range.padded(TimeDelta::days(2), TimeDelta::days(2));
    let utc = (
        padded.start.with_timezone(&Utc),
        padded.end.with_timezone(&Utc),
    );
    let fetched = fetch(state, calendars, ComponentKind::Event, Some(utc)).await?;

    let mut out: Vec<Occurrence> = Vec::new();
    for (calendar, obj, cal) in parsed(&fetched) {
        let r = ObjectRef {
            calendar,
            resource: &obj.resource,
            etag: obj.etag.as_deref(),
        };
        out.extend(events::occurrences(&cal, r, display, &range));
    }
    out.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

#[derive(Deserialize, Default, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum StatusFilter {
    #[default]
    Open,
    All,
}

#[derive(Deserialize)]
struct TodosQuery {
    calendars: Option<String>,
    #[serde(default)]
    status: StatusFilter,
}

async fn list_todos(
    state: UserState,
    Query(q): Query<TodosQuery>,
) -> Result<Json<Vec<Todo>>, AppError> {
    Ok(Json(
        load_todos(&state, q.calendars, q.status == StatusFilter::All).await?,
    ))
}

/// Tasks in the given lists (comma-separated; default: all that hold tasks),
/// only open ones unless `all`, sorted by due date, priority and title.
pub(crate) async fn load_todos(
    state: &UserState,
    calendars: Option<String>,
    all: bool,
) -> Result<Vec<Todo>, AppError> {
    let display = state.timezone;
    let fetched = fetch(state, calendars, ComponentKind::Todo, None).await?;
    let mut out: Vec<Todo> = Vec::new();
    for (calendar, obj, cal) in parsed(&fetched) {
        let r = ObjectRef {
            calendar,
            resource: &obj.resource,
            etag: obj.etag.as_deref(),
        };
        out.extend(
            todos::todos(&cal, r, display)
                .into_iter()
                .filter(|t| all || t.is_open()),
        );
    }
    out.sort_by(|a, b| todos::compare(a, b, display));
    Ok(out)
}

/// Query the requested calendars (or all that support `component`) concurrently.
async fn fetch(
    state: &UserState,
    calendars: Option<String>,
    component: ComponentKind,
    range: Option<(chrono::DateTime<Utc>, chrono::DateTime<Utc>)>,
) -> Result<Vec<(String, Vec<CalendarObject>)>, AppError> {
    let ids: Vec<String> = match calendars {
        Some(list) => list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        None => state
            .caldav
            .list_calendars()
            .await?
            .into_iter()
            .filter(|c| c.components.contains(&component))
            .map(|c| c.id)
            .collect(),
    };
    let results = try_join_all(
        ids.iter()
            .map(|id| state.caldav.query(id, component, range)),
    )
    .await?;
    Ok(ids.into_iter().zip(results).collect())
}

/// Parse each fetched object, skipping (and logging) any that are malformed.
fn parsed(
    fetched: &[(String, Vec<CalendarObject>)],
) -> impl Iterator<Item = (&str, &CalendarObject, ical::Component)> {
    fetched.iter().flat_map(|(calendar, objects)| {
        objects.iter().filter_map(move |obj| match ical::parse_calendar(&obj.data) {
            Ok(cal) => Some((calendar.as_str(), obj, cal)),
            Err(e) => {
                tracing::warn!(calendar, resource = %obj.resource, error = %e, "skipping unparseable calendar object");
                None
            }
        })
    })
}
