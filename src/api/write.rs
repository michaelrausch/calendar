//! Creating, editing and deleting events and tasks.
//!
//! Every change to an existing item must carry the ETag the client last saw
//! (`If-Match`); Radicale rejects the write if the item changed meanwhile and
//! the client gets `409 Conflict`.

use axum::{
    Json, Router,
    extract::Path,
    http::{HeaderMap, StatusCode, header},
    routing::{patch, post},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::{
    caldav::Precondition,
    edit::{EditError, parse_local},
    error::AppError,
    events::edit::{self as edit, EventFields, Times},
    ical::{self, Component},
    model::Local,
    state::{AppState, UserState},
    todos::edit::{self as edit_todo, TodoFields},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/events/{calendar}", post(create_event))
        .route(
            "/events/{calendar}/{resource}",
            patch(update_event).delete(delete_item),
        )
        .route(
            "/events/{calendar}/{resource}/share",
            post(share_event).delete(unshare_event),
        )
        .route("/todos/{calendar}", post(create_todo))
        .route(
            "/todos/{calendar}/{resource}",
            patch(update_todo).delete(delete_item),
        )
        .route("/todos/{calendar}/{resource}/complete", post(complete_todo))
}

/// Where an item lives after a write, and its new ETag when the server reported one.
#[derive(Debug, Serialize)]
pub(crate) struct Saved {
    pub calendar: String,
    pub resource: String,
    pub uid: String,
    pub etag: Option<String>,
}

// ---- events ----

// The request bodies are also what the assistant proposes (`crate::ai`), so they serialize too.

#[derive(Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct NewEvent {
    #[serde(flatten)]
    pub fields: EventFields,
    pub start: String,
    pub end: String,
}

async fn create_event(
    state: UserState,
    Path(calendar): Path<String>,
    Json(body): Json<NewEvent>,
) -> Result<(StatusCode, Json<Saved>), AppError> {
    Ok((StatusCode::CREATED, Json(save_new_event(&state, calendar, &body).await?)))
}

// The `save_*` functions are the writes themselves, without HTTP: the handlers
// call them, and so does the Signal bot when the user accepts a proposal.

pub(crate) async fn save_new_event(state: &UserState, calendar: String, body: &NewEvent) -> Result<Saved, AppError> {
    let times = Times::parse_pair(Some(&body.start), Some(&body.end))?.expect("both given");
    create(state, calendar, |uid| {
        edit::new_event(uid, &body.fields, times, state.timezone, Utc::now())
    })
    .await
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct EventPatch {
    #[serde(flatten)]
    pub fields: EventFields,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    /// For a repeating event: where the occurrence being edited started before the
    /// change, so `start` and `end` move the whole series by the same amount.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<String>,
    /// Move the event to this calendar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar: Option<String>,
}

async fn update_event(
    state: UserState,
    Path((calendar, resource)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<EventPatch>,
) -> Result<Json<Saved>, AppError> {
    let etag = if_match(&headers)?;
    Ok(Json(save_event(&state, calendar, resource, &etag, &body).await?))
}

pub(crate) async fn save_event(
    state: &UserState,
    calendar: String,
    resource: String,
    etag: &str,
    body: &EventPatch,
) -> Result<Saved, AppError> {
    let times = Times::parse_pair(body.start.as_deref(), body.end.as_deref())?;
    let occurrence = body.occurrence.as_deref().map(parse_local).transpose()?;
    let tz = state.timezone;
    let (saved, ()) = modify(state, calendar, resource, etag, body.calendar.clone(), |cal| {
        edit::edit_event(cal, &body.fields, times, occurrence, tz, Utc::now())
    })
    .await?;
    Ok(saved)
}

#[derive(Serialize)]
struct Shared {
    #[serde(flatten)]
    saved: Saved,
    /// Path of the public page, e.g. `/e/personal/abc/0123…`.
    url: String,
}

/// Turn on the public link for an event (or return the one it already has).
async fn share_event(
    state: UserState,
    Path((calendar, resource)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Shared>, AppError> {
    let etag = if_match(&headers)?;
    let (saved, token) = modify(&state, calendar, resource, &etag, None, |cal| {
        crate::share::add_token(cal).ok_or_else(|| EditError("this item has no event to share".into()))
    })
    .await?;
    // The public link carries no user; this is how it finds whose calendar to open.
    state.store.add_share(&state.user_id, &token, &saved.calendar, &saved.resource).await?;
    let url = crate::share::share_path(&saved.calendar, &saved.resource, &token);
    tracing::info!(calendar = %saved.calendar, resource = %saved.resource, "event shared");
    Ok(Json(Shared { saved, url }))
}

/// Turn the public link off; links handed out stop working.
async fn unshare_event(
    state: UserState,
    Path((calendar, resource)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Saved>, AppError> {
    let etag = if_match(&headers)?;
    let (saved, ()) = modify(&state, calendar, resource, &etag, None, |cal| {
        crate::share::remove_token(cal);
        Ok(())
    })
    .await?;
    state.store.remove_shares(&state.user_id, &saved.calendar, &saved.resource).await?;
    Ok(Json(saved))
}

// ---- tasks ----

async fn create_todo(
    state: UserState,
    Path(calendar): Path<String>,
    Json(fields): Json<TodoFields>,
) -> Result<(StatusCode, Json<Saved>), AppError> {
    Ok((StatusCode::CREATED, Json(save_new_todo(&state, calendar, &fields).await?)))
}

pub(crate) async fn save_new_todo(state: &UserState, calendar: String, fields: &TodoFields) -> Result<Saved, AppError> {
    create(state, calendar, |uid| {
        edit_todo::new_todo(uid, fields, state.timezone, Utc::now())
    })
    .await
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct TodoPatch {
    #[serde(flatten)]
    pub fields: TodoFields,
    /// Move the task to this list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar: Option<String>,
}

async fn update_todo(
    state: UserState,
    Path((calendar, resource)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<TodoPatch>,
) -> Result<Json<Saved>, AppError> {
    let etag = if_match(&headers)?;
    Ok(Json(save_todo(&state, calendar, resource, &etag, &body).await?))
}

pub(crate) async fn save_todo(
    state: &UserState,
    calendar: String,
    resource: String,
    etag: &str,
    body: &TodoPatch,
) -> Result<Saved, AppError> {
    let tz = state.timezone;
    let (saved, ()) = modify(state, calendar, resource, etag, body.calendar.clone(), |cal| {
        edit_todo::edit_todo(cal, &body.fields, tz, Utc::now())
    })
    .await?;
    Ok(saved)
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CompleteBody {
    pub done: bool,
}

#[derive(Serialize)]
pub(crate) struct Completed {
    #[serde(flatten)]
    pub saved: Saved,
    /// `completed`, `reopened`, or `advanced` (a repeating task moved to its next date).
    pub result: &'static str,
    pub next_due: Option<Local>,
}

async fn complete_todo(
    state: UserState,
    Path((calendar, resource)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<CompleteBody>,
) -> Result<Json<Completed>, AppError> {
    let etag = if_match(&headers)?;
    Ok(Json(save_completed(&state, calendar, resource, &etag, body.done).await?))
}

pub(crate) async fn save_completed(
    state: &UserState,
    calendar: String,
    resource: String,
    etag: &str,
    done: bool,
) -> Result<Completed, AppError> {
    let tz = state.timezone;
    let (saved, completion) = modify(state, calendar, resource, etag, None, |cal| {
        edit_todo::set_completed(cal, done, tz, Utc::now())
    })
    .await?;
    Ok(Completed {
        saved,
        result: completion.name(),
        next_due: completion.next_due(),
    })
}

// ---- shared ----

async fn delete_item(
    state: UserState,
    Path((calendar, resource)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, AppError> {
    let etag = if_match(&headers)?;
    remove(&state, &calendar, &resource, &etag).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Delete an event or task, guarded by its ETag.
pub(crate) async fn remove(state: &UserState, calendar: &str, resource: &str, etag: &str) -> Result<(), AppError> {
    state.caldav.delete_object(calendar, resource, etag).await?;
    tracing::info!(%calendar, %resource, "item deleted");
    Ok(())
}

/// Build a new object with a fresh UID and store it without overwriting anything.
async fn create(
    state: &UserState,
    calendar: String,
    build: impl FnOnce(&str) -> Result<Component, EditError>,
) -> Result<Saved, AppError> {
    let uid = uuid::Uuid::new_v4().to_string();
    let resource = format!("{uid}.ics");
    let cal = build(&uid)?;
    let etag = state
        .caldav
        .put_object(
            &calendar,
            &resource,
            cal.to_ics(),
            Precondition::IfNoneMatch,
        )
        .await?;
    tracing::info!(%calendar, %resource, "item created");
    Ok(Saved {
        calendar,
        resource,
        uid,
        etag,
    })
}

/// Read an object, change it, write it back guarded by the client's ETag, and
/// optionally move it to another calendar.
async fn modify<T>(
    state: &UserState,
    calendar: String,
    resource: String,
    etag: &str,
    move_to: Option<String>,
    change: impl FnOnce(&mut Component) -> Result<T, EditError>,
) -> Result<(Saved, T), AppError> {
    let obj = state.caldav.get_object(&calendar, &resource).await?;
    let mut cal = ical::parse_calendar(&obj.data)
        .map_err(|e| AppError::BadRequest(format!("this item can't be edited: {e}")))?;
    let out = change(&mut cal)?;
    let uid = cal
        .components
        .iter()
        .filter(|c| c.name != "VTIMEZONE")
        .find_map(|c| c.text("UID"))
        .unwrap_or_default();

    // The write is guarded by the client's ETag, not the one we just read, so a
    // change made since the client loaded the item is detected.
    let new_etag = state
        .caldav
        .put_object(
            &calendar,
            &resource,
            cal.to_ics(),
            Precondition::IfMatch(etag),
        )
        .await?;

    let saved = match move_to.filter(|target| *target != calendar) {
        Some(target) => {
            state
                .caldav
                .move_object(&calendar, &resource, &target, new_etag.as_deref())
                .await?;
            tracing::info!(from = %calendar, to = %target, %resource, "item moved");
            // MOVE doesn't report the ETag at the destination; clients refetch.
            Saved {
                calendar: target,
                resource,
                uid,
                etag: None,
            }
        }
        None => {
            tracing::info!(%calendar, %resource, "item updated");
            Saved {
                calendar,
                resource,
                uid,
                etag: new_etag,
            }
        }
    };
    Ok((saved, out))
}

fn if_match(headers: &HeaderMap) -> Result<String, AppError> {
    headers
        .get(header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .ok_or(AppError::PreconditionRequired)
}
