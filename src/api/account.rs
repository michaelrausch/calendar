//! Connecting a calendar server (any CalDAV service) to the logged-in user's account.
//!
//! - `GET /api/account`: whether one is connected, and which
//! - `PUT /api/account`: test a server and, if it works, make it the user's account
//! - `DELETE /api/account`: disconnect it
//!
//! Nothing is saved unless the login actually works, and the password is never
//! sent back.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::get,
};
use reqwest::StatusCode as Upstream;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    auth::User,
    caldav::{self, CalDavClient, HostPolicy},
    error::AppError,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/account", get(show).put(connect).delete(disconnect))
}

/// Connection attempts one person may make per window. Each one makes the
/// server contact an address they chose, so it isn't unlimited.
const ATTEMPTS: usize = 10;
const WINDOW: Duration = Duration::from_secs(10 * 60);

/// Recent connection attempts by user.
#[derive(Default)]
pub struct Attempts(Mutex<HashMap<String, VecDeque<Instant>>>);

impl Attempts {
    /// Record an attempt; `false` if the user has made too many.
    fn allow(&self, user_id: &str) -> bool {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, v| v.back().is_some_and(|t| t.elapsed() < WINDOW));
        let recent = all.entry(user_id.to_owned()).or_default();
        while recent.front().is_some_and(|t| t.elapsed() >= WINDOW) {
            recent.pop_front();
        }
        if recent.len() >= ATTEMPTS {
            return false;
        }
        recent.push_back(Instant::now());
        true
    }
}

#[derive(Serialize)]
struct Account {
    connected: bool,
    url: Option<String>,
    username: Option<String>,
}

async fn show(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
) -> Result<Json<Account>, AppError> {
    let account = state.store.account_for(&user.id).await?;
    Ok(Json(Account {
        connected: account.is_some(),
        url: account.as_ref().map(|a| a.url.clone()),
        username: account.map(|a| a.username),
    }))
}

#[derive(Deserialize)]
struct ConnectRequest {
    /// `https://cal.example.com/dav/`, or just `cal.example.com`.
    url: String,
    username: String,
    password: String,
}

#[derive(Serialize)]
struct Connected {
    url: String,
    username: String,
    /// Names of the calendars found, so the person can see it worked.
    calendars: Vec<String>,
}

async fn connect(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    Json(req): Json<ConnectRequest>,
) -> Result<Json<Connected>, AppError> {
    let username = req.username.trim().to_owned();
    if req.url.trim().is_empty() || username.is_empty() || req.password.is_empty() {
        return Err(AppError::BadRequest("enter the server address, username and password".into()));
    }
    if req.url.len() > 2048 || username.len() > 256 || req.password.len() > 1024 {
        return Err(AppError::BadRequest("one of those is too long".into()));
    }
    let base = parse_server_url(&req.url)?;
    if !state.connect_attempts.allow(&user.id) {
        return Err(AppError::BadRequest(
            "too many attempts; wait a few minutes and try again".into(),
        ));
    }

    let row = state.store.user_by_id(&user.id).await?.ok_or(AppError::Unauthorized)?;
    let policy = state.host_policy(row.is_owner);
    let (found, calendars) = try_server(&base, &username, &req.password, policy)
        .await
        .map_err(|e| {
            tracing::info!(error = %e, user = %user.id, "calendar server connection failed");
            AppError::BadRequest(explain(&e))
        })?;

    state
        .store
        .replace_account(&user.id, found.as_str(), &username, &req.password)
        .await?;
    tracing::info!(user = %user.id, host = found.host_str().unwrap_or(""), "calendar account connected");
    Ok(Json(Connected {
        url: found.to_string(),
        username,
        calendars: calendars.into_iter().map(|c| c.name).collect(),
    }))
}

async fn disconnect(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
) -> Result<StatusCode, AppError> {
    state.store.delete_accounts(&user.id).await?;
    tracing::info!(user = %user.id, "calendar account disconnected");
    Ok(StatusCode::NO_CONTENT)
}

/// A server address as typed: with or without `https://`.
fn parse_server_url(input: &str) -> Result<Url, AppError> {
    let input = input.trim();
    let with_scheme = if input.contains("://") { input.to_owned() } else { format!("https://{input}") };
    let mut url = Url::parse(&with_scheme)
        .map_err(|_| AppError::BadRequest("that doesn't look like a server address".into()))?;
    if url.host().is_none() {
        return Err(AppError::BadRequest("that doesn't look like a server address".into()));
    }
    url.set_fragment(None);
    Ok(url)
}

/// Find the CalDAV service and prove the login works by listing its calendars.
/// A bare domain tries `/.well-known/caldav` first (RFC 6764); a failed attempt
/// falls back to the address as given. Returns the address that worked.
async fn try_server(
    base: &Url,
    username: &str,
    password: &str,
    policy: HostPolicy,
) -> Result<(Url, Vec<caldav::Calendar>), caldav::Error> {
    let first = CalDavClient::new(base.clone(), username.to_owned(), password.to_owned(), policy)?;
    let mut candidates = Vec::new();
    if matches!(base.path(), "" | "/")
        && let Some(found) = first.well_known().await
    {
        candidates.push(found);
    }
    candidates.push(base.clone());

    let mut failure = None;
    for url in candidates {
        let client = CalDavClient::new(url.clone(), username.to_owned(), password.to_owned(), policy)?;
        match client.list_calendars().await {
            Ok(calendars) => return Ok((url, calendars)),
            // Keep the most useful complaint: a wrong password says more than "not found".
            Err(e) => {
                if failure.as_ref().is_none_or(|f| rank(&e) > rank(f)) {
                    failure = Some(e);
                }
            }
        }
    }
    Err(failure.expect("there is always one candidate"))
}

fn rank(e: &caldav::Error) -> u8 {
    match e {
        caldav::Error::Refused(_) => 3,
        caldav::Error::Status { status, .. } if matches!(*status, Upstream::UNAUTHORIZED | Upstream::FORBIDDEN) => 3,
        caldav::Error::Http(_) => 1,
        _ => 2,
    }
}

/// What to tell the person when connecting fails.
fn explain(e: &caldav::Error) -> String {
    match e {
        caldav::Error::Refused(why) => why.clone(),
        caldav::Error::Status { status, .. } => match *status {
            Upstream::UNAUTHORIZED | Upstream::FORBIDDEN => "The server rejected that username or password. \
                Services like iCloud, Fastmail and Google need an app-specific password, not your usual one."
                .into(),
            Upstream::NOT_FOUND | Upstream::METHOD_NOT_ALLOWED | Upstream::NOT_IMPLEMENTED => {
                "That address doesn't seem to be a CalDAV calendar server. Check the address.".into()
            }
            s => format!("The server answered with an error ({s}). Check the address and try again."),
        },
        caldav::Error::NotFound => "That address doesn't seem to be a CalDAV calendar server. Check the address.".into(),
        caldav::Error::Xml(_) | caldav::Error::Protocol(_) => {
            "That address answered, but not like a CalDAV calendar server. Check the address.".into()
        }
        caldav::Error::TooLarge => "The server's answer was unexpectedly large.".into(),
        caldav::Error::Http(e) if e.is_timeout() => "The server took too long to answer.".into(),
        caldav::Error::Http(e) if e.is_connect() => {
            // Our resolver's refusals (a name that points at a private address) surface here.
            let chain = format!("{e:?}");
            if chain.contains("private network") {
                "That address is on a private network.".into()
            } else {
                "Couldn't connect to that server. Check the address.".into()
            }
        }
        caldav::Error::Http(_) => "Couldn't talk to that server. Check the address.".into(),
        caldav::Error::PreconditionFailed => "The server refused the request.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_can_be_typed_without_a_scheme() {
        assert_eq!(parse_server_url("cal.example.com").unwrap().as_str(), "https://cal.example.com/");
        assert_eq!(
            parse_server_url("  https://cal.example.com/dav/#x ").unwrap().as_str(),
            "https://cal.example.com/dav/"
        );
        assert_eq!(parse_server_url("http://h:5232/x").unwrap().port(), Some(5232));
        assert!(parse_server_url("").is_err());
        assert!(parse_server_url("https://").is_err());
        assert!(parse_server_url("not a url at all").is_err());
        // The scheme is policed later, by the host policy.
        assert_eq!(parse_server_url("ftp://x.example.com").unwrap().scheme(), "ftp");
    }

    #[test]
    fn attempts_are_limited_per_user() {
        let a = Attempts::default();
        for _ in 0..ATTEMPTS {
            assert!(a.allow("u1"));
        }
        assert!(!a.allow("u1"), "the eleventh is refused");
        assert!(a.allow("u2"), "someone else is unaffected");
    }
}
