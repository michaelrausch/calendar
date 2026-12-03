//! Optional AI features, backed by the Claude API (configured under `[ai]`):
//!
//! - [`parse`]: turn typed or pasted text into events and tasks
//! - [`briefing`]: a short summary of the day for the Today view
//! - [`assistant`]: a chat that reads the calendar and proposes changes
//! - [`helpers`]: suggest times, break a task into steps, write an event's notes
//! - [`digest`]: the Signal bot's good-morning and good-night messages
//!
//! Nothing here writes to the calendar: the assistant only *proposes* changes,
//! and the browser applies the ones the user accepts through the normal API.
//! Only what each feature needs is sent to the Claude API.

mod assistant;
mod briefing;
mod client;
mod digest;
mod helpers;
mod parse;
mod slots;

use std::{collections::HashMap, sync::Mutex};

use axum::{
    Router,
    routing::{get, post},
};
use chrono::{NaiveDate, NaiveDateTime, Utc};
use chrono_tz::Tz;

use crate::{
    caldav::{Calendar, ComponentKind},
    config::AiConfig,
    error::AppError,
    model::Local,
    state::{AppState, UserState},
};

use client::Claude;

pub(crate) use assistant::{Action, Channel};
pub(crate) use digest::Digest;

/// The AI features' client and in-memory state.
pub struct Ai {
    claude: Claude,
    /// Recent briefings, newest first, by a hash of what each was written from.
    briefing: tokio::sync::Mutex<Vec<(u64, String)>>,
    /// Assistant conversations by id.
    conversations: Mutex<HashMap<String, assistant::Entry>>,
    /// Each request costs money, so people other than the owner are limited:
    /// a short burst limit and a daily one.
    burst: crate::limits::Limiter,
    daily: Option<crate::limits::Limiter>,
}

impl Ai {
    pub fn new(config: &AiConfig) -> anyhow::Result<Self> {
        tracing::info!(model = %config.model, "AI features on");
        Ok(Self {
            claude: Claude::new(config.api_key.clone(), config.model.clone())?,
            briefing: tokio::sync::Mutex::new(Vec::new()),
            conversations: Mutex::new(HashMap::new()),
            burst: crate::limits::Limiter::new(12, std::time::Duration::from_secs(60)),
            daily: (config.daily_limit > 0).then(|| {
                crate::limits::Limiter::new(config.daily_limit as usize, std::time::Duration::from_secs(86_400))
            }),
        })
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/parse", post(parse::parse))
        .route("/briefing", get(briefing::briefing))
        .route("/chat", post(assistant::chat))
        .route("/suggest-times", post(helpers::suggest_times))
        .route("/breakdown", post(helpers::breakdown))
        .route("/describe", post(helpers::describe))
}

/// The AI features, if configured, counting this request against the person's limits.
fn ai(state: &UserState) -> Result<&Ai, AppError> {
    let ai = state
        .ai
        .as_ref()
        .ok_or_else(|| AppError::BadRequest("set [ai] in the config to use the AI features".into()))?;
    if !state.is_owner {
        if !ai.burst.allow(&state.user_id) {
            return Err(AppError::TooManyRequests("slow down a little and try again in a minute".into()));
        }
        if let Some(daily) = &ai.daily
            && !daily.allow(&state.user_id)
        {
            return Err(AppError::TooManyRequests("you've reached today's limit for AI features; it resets over the next 24 hours".into()));
        }
    }
    Ok(ai)
}

/// Wall-clock now in the configured zone.
fn now_local(tz: Tz) -> NaiveDateTime {
    Utc::now().with_timezone(&tz).naive_local()
}

/// "Wednesday 2 December 2026, 14:05 (Pacific/Auckland)", for prompts.
fn now_text(tz: Tz) -> String {
    format!(
        "{} ({})",
        now_local(tz).format("%A %-d %B %Y, %H:%M"),
        tz.name()
    )
}

fn naive(l: Local) -> NaiveDateTime {
    match l {
        Local::Date(d) => d.and_hms_opt(0, 0, 0).expect("midnight exists"),
        Local::DateTime(dt) => dt,
    }
}

fn date_text(d: NaiveDate) -> String {
    d.format("%a %-d %b").to_string()
}

/// "Thu 3 Dec, 10:00" or "Thu 3 Dec".
fn local_text(l: Local) -> String {
    match l {
        Local::Date(d) => date_text(d),
        Local::DateTime(dt) => dt.format("%a %-d %b, %H:%M").to_string(),
    }
}

/// "Thu 3 Dec, 10:00–11:00", "Thu 3 Dec" (all day, end exclusive) or "Thu 3 – Sat 5 Dec".
fn span_text(start: Local, end: Local) -> String {
    match (start, end) {
        (Local::Date(s), Local::Date(e)) => {
            let last = e.pred_opt().unwrap_or(e).max(s);
            if last == s {
                date_text(s)
            } else {
                format!("{} – {}", date_text(s), date_text(last))
            }
        }
        (Local::DateTime(s), Local::DateTime(e)) if s.date() == e.date() => {
            format!("{}–{}", s.format("%a %-d %b, %H:%M"), e.format("%H:%M"))
        }
        _ => format!("{} – {}", local_text(start), local_text(end)),
    }
}

/// "- id: Name" lines for the calendars that hold `kind`.
fn calendar_lines(calendars: &[Calendar], kind: ComponentKind) -> String {
    calendars
        .iter()
        .filter(|c| c.components.contains(&kind))
        .map(|c| format!("- {}: {}", c.id, c.name))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans() {
        let p = |s| Local::parse(s).unwrap();
        assert_eq!(span_text(p("2026-12-03T10:00"), p("2026-12-03T11:30")), "Thu 3 Dec, 10:00–11:30");
        assert_eq!(span_text(p("2026-12-03"), p("2026-12-04")), "Thu 3 Dec");
        assert_eq!(span_text(p("2026-12-03"), p("2026-12-06")), "Thu 3 Dec – Sat 5 Dec");
    }
}
