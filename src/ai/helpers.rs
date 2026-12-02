//! Smaller helpers used from the editors:
//!
//! - `POST /api/ai/suggest-times`: good times for a new event, from the free
//!   time around existing events, allowing for travel between places
//! - `POST /api/ai/breakdown`: split a task into steps with due dates
//! - `POST /api/ai/describe`: write an event's notes (e.g. before sharing it)

use axum::{Json, extract::State};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    api::read::load_events,
    edit::{MAX_TITLE, check_required},
    error::AppError,
    model::Local,
    state::AppState,
};

use super::{ai, naive, now_local, now_text, slots};

// ---- suggesting times ----

const SUGGEST_SYSTEM: &str = "\
You suggest times for a new event in the user's calendar. You get the event, the user's schedule on the \
days in question, and the free slots that fit it. Pick up to 3 of the best start times. Each suggestion must \
fit entirely inside one free slot. Prefer times that leave room to travel to and from events at other places \
(about 30 minutes unless clearly close), don't cram the event between back-to-back meetings, suit the kind \
of event (lunch around midday, a run in the morning or evening), and are spread over different days when \
possible. reason: a few words on why, e.g. \"free morning, nothing after\". Times: YYYY-MM-DDTHH:MM.";

#[derive(Deserialize)]
pub struct SuggestRequest {
    title: String,
    location: Option<String>,
    duration_minutes: i64,
    /// First day to look at, `YYYY-MM-DD`; default today.
    from: Option<String>,
    /// Number of days to look at; default 7.
    days: Option<i64>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Suggestion {
    start: String,
    end: String,
    reason: String,
}

#[derive(Serialize, Deserialize)]
pub struct Suggestions {
    suggestions: Vec<Suggestion>,
}

pub async fn suggest_times(
    State(state): State<AppState>,
    Json(req): Json<SuggestRequest>,
) -> Result<Json<Suggestions>, AppError> {
    let ai = ai(&state)?;
    check_required(&req.title, MAX_TITLE, "the title")?;
    if !(5..=12 * 60).contains(&req.duration_minutes) {
        return Err(AppError::BadRequest("the duration must be 5 minutes to 12 hours".into()));
    }
    let now = now_local(state.timezone);
    let from_day = match req.from.as_deref() {
        Some(d) => NaiveDate::parse_from_str(d, "%Y-%m-%d")
            .map_err(|_| AppError::BadRequest("from must be YYYY-MM-DD".into()))?,
        None => now.date(),
    };
    let days = req.days.unwrap_or(7).clamp(1, 31);
    let to_day = from_day + TimeDelta::days(days);
    // Never suggest the past; start from the next quarter hour.
    let from = from_day
        .and_time(NaiveTime::MIN)
        .max(round_up_15(now));
    let to = to_day.and_time(NaiveTime::MIN);
    if to <= from {
        return Ok(Json(Suggestions { suggestions: vec![] }));
    }

    let fmt = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    let events = load_events(&state, &fmt(from_day), &fmt(to_day), None).await?;
    let duration = TimeDelta::minutes(req.duration_minutes);
    let free = slots::free_slots(
        &slots::busy(&events),
        from,
        to,
        NaiveTime::from_hms_opt(7, 0, 0).expect("valid"),
        NaiveTime::from_hms_opt(21, 0, 0).expect("valid"),
        duration,
    );
    if free.is_empty() {
        return Ok(Json(Suggestions { suggestions: vec![] }));
    }

    let mut schedule = String::new();
    for o in events.iter().filter(|o| o.status.as_deref() != Some("CANCELLED")) {
        let when = if o.all_day {
            format!("{} all day", naive(o.start).format("%a %-d %b"))
        } else {
            format!(
                "{}–{}",
                naive(o.start).format("%a %-d %b %H:%M"),
                naive(o.end).format("%H:%M")
            )
        };
        let at = o
            .location
            .as_deref()
            .filter(|l| !l.is_empty())
            .map(|l| format!(" (at {l})"))
            .unwrap_or_default();
        schedule.push_str(&format!("- {when} {}{at}\n", o.title));
    }
    let free_text: String = free
        .iter()
        .take(80)
        .map(|s| format!("- {} to {}\n", s.start.format("%Y-%m-%dT%H:%M"), s.end.format("%Y-%m-%dT%H:%M")))
        .collect();
    let prompt = format!(
        "Now: {}\n\nNew event: {}{}, {} minutes.\n\nSchedule:\n{}\nFree slots that fit:\n{}",
        now_text(state.timezone),
        req.title.trim(),
        req.location
            .as_deref()
            .filter(|l| !l.trim().is_empty())
            .map(|l| format!(" at {}", l.trim()))
            .unwrap_or_default(),
        req.duration_minutes,
        if schedule.is_empty() { "(nothing)\n".into() } else { schedule },
        free_text
    );
    let schema = json!({
        "type": "object",
        "properties": { "suggestions": { "type": "array", "items": {
            "type": "object",
            "properties": {
                "start": { "type": "string" }, "end": { "type": "string" }, "reason": { "type": "string" }
            },
            "required": ["start", "end", "reason"],
            "additionalProperties": false
        }}},
        "required": ["suggestions"],
        "additionalProperties": false
    });
    let got: Suggestions = ai.claude.json("suggest-times", SUGGEST_SYSTEM, prompt, schema, "low").await?;
    Ok(Json(Suggestions {
        suggestions: valid_suggestions(got.suggestions, &free, duration),
    }))
}

fn round_up_15(t: NaiveDateTime) -> NaiveDateTime {
    let minutes = t.and_utc().timestamp().div_euclid(60);
    let up = (minutes + 14).div_euclid(15) * 15;
    chrono::DateTime::from_timestamp(up * 60, 0)
        .map(|d| d.naive_utc())
        .unwrap_or(t)
}

/// Keep suggestions that fit in a free slot; their end is set from the duration.
fn valid_suggestions(s: Vec<Suggestion>, free: &[slots::Slot], duration: TimeDelta) -> Vec<Suggestion> {
    s.into_iter()
        .filter_map(|mut x| {
            let Some(Local::DateTime(start)) = Local::parse(x.start.trim()) else {
                return None;
            };
            let end = start + duration;
            free.iter().any(|f| f.start <= start && end <= f.end).then(|| {
                x.start = start.format("%Y-%m-%dT%H:%M").to_string();
                x.end = end.format("%Y-%m-%dT%H:%M").to_string();
                x
            })
        })
        .take(3)
        .collect()
}

// ---- breaking a task down ----

const BREAKDOWN_SYSTEM: &str = "\
You break a task from the user's to-do list into 3 to 8 concrete next steps, in order. \
Titles are short and start with a verb. If the task has a due date, give steps due dates on or before it, \
spaced sensibly from today; otherwise give a due date only where one is natural, else \"\". \
Due dates: YYYY-MM-DD. priority: 1 high, 5 medium, 9 low, 0 none (usually 0). \
Don't repeat the task itself as a step.";

#[derive(Deserialize)]
pub struct BreakdownRequest {
    title: String,
    description: Option<String>,
    due: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Steps {
    steps: Vec<Step>,
}

#[derive(Serialize, Deserialize)]
struct Step {
    title: String,
    due: String,
    priority: u8,
}

pub async fn breakdown(
    State(state): State<AppState>,
    Json(req): Json<BreakdownRequest>,
) -> Result<Json<Steps>, AppError> {
    let ai = ai(&state)?;
    check_required(&req.title, MAX_TITLE, "the title")?;
    let mut prompt = format!("Today: {}\n\nTask: {}", now_text(state.timezone), req.title.trim());
    if let Some(d) = req.due.as_deref().filter(|d| !d.trim().is_empty()) {
        prompt.push_str(&format!("\nDue: {d}"));
    }
    if let Some(n) = req.description.as_deref().filter(|n| !n.trim().is_empty()) {
        prompt.push_str(&format!("\nNotes: {}", n.chars().take(4000).collect::<String>()));
    }
    let schema = json!({
        "type": "object",
        "properties": { "steps": { "type": "array", "items": {
            "type": "object",
            "properties": {
                "title": { "type": "string" }, "due": { "type": "string" }, "priority": { "type": "integer" }
            },
            "required": ["title", "due", "priority"],
            "additionalProperties": false
        }}},
        "required": ["steps"],
        "additionalProperties": false
    });
    let mut got: Steps = ai.claude.json("breakdown", BREAKDOWN_SYSTEM, prompt, schema, "low").await?;
    got.steps.retain(|s| !s.title.trim().is_empty());
    for s in &mut got.steps {
        s.title = s.title.trim().to_owned();
        if !matches!(Local::parse(s.due.trim()), Some(Local::Date(_))) {
            s.due.clear();
        }
        if s.priority > 9 {
            s.priority = 0;
        }
    }
    got.steps.truncate(10);
    Ok(Json(got))
}

// ---- writing an event's notes ----

const DESCRIBE_SYSTEM: &str = "\
You write the notes for an event in the user's calendar, which they may share with guests through a public \
link. Write 1 to 3 friendly, plain sentences from the details given: what it is, when and where, and anything \
useful from the existing notes. Use only the facts given; never invent an agenda, dress code, food, parking or \
other details. No markdown, no emoji, no sign-off.";

#[derive(Deserialize)]
pub struct DescribeRequest {
    title: String,
    location: Option<String>,
    start: String,
    end: String,
    description: Option<String>,
}

#[derive(Serialize)]
pub struct Described {
    description: String,
}

pub async fn describe(
    State(state): State<AppState>,
    Json(req): Json<DescribeRequest>,
) -> Result<Json<Described>, AppError> {
    let ai = ai(&state)?;
    check_required(&req.title, MAX_TITLE, "the title")?;
    let (Some(start), Some(end)) = (Local::parse(&req.start), Local::parse(&req.end)) else {
        return Err(AppError::BadRequest("start and end must be YYYY-MM-DD or YYYY-MM-DDTHH:MM".into()));
    };
    let mut prompt = format!(
        "Event: {}\nWhen: {}",
        req.title.trim(),
        super::span_text(start, end)
    );
    if let Some(l) = req.location.as_deref().filter(|l| !l.trim().is_empty()) {
        prompt.push_str(&format!("\nWhere: {}", l.trim()));
    }
    if let Some(n) = req.description.as_deref().filter(|n| !n.trim().is_empty()) {
        prompt.push_str(&format!(
            "\nExisting notes: {}",
            n.chars().take(4000).collect::<String>()
        ));
    }
    let description = ai.claude.text("describe", DESCRIBE_SYSTEM, prompt, "low").await?;
    Ok(Json(Described { description }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap()
    }

    #[test]
    fn rounds_to_the_next_quarter_hour() {
        assert_eq!(round_up_15(t("2026-12-02T14:01")), t("2026-12-02T14:15"));
        assert_eq!(round_up_15(t("2026-12-02T14:15")), t("2026-12-02T14:15"));
        assert_eq!(round_up_15(t("2026-12-02T23:50")), t("2026-12-03T00:00"));
    }

    #[test]
    fn suggestions_must_fit_free_time() {
        let free = [slots::Slot { start: t("2026-12-03T10:00"), end: t("2026-12-03T12:00") }];
        let s = |start: &str| Suggestion { start: start.into(), end: String::new(), reason: "r".into() };
        let kept = valid_suggestions(
            vec![s("2026-12-03T10:30"), s("2026-12-03T11:30"), s("2026-12-03"), s("nonsense")],
            &free,
            TimeDelta::minutes(60),
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].start, "2026-12-03T10:30");
        assert_eq!(kept[0].end, "2026-12-03T11:30");
    }
}
