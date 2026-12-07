//! `POST /api/ai/parse`: turn a typed note ("lunch with Sam thu 12:30 then
//! dentist at 3") or a pasted email or booking confirmation into events and
//! tasks. Nothing is saved: the browser shows the result for the user to check.

use axum::{Json, extract::State};
use chrono::TimeDelta;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    caldav::{Calendar, ComponentKind},
    edit::check_required,
    error::AppError,
    model::Local,
    state::AppState,
};

use super::{ai, calendar_lines, now_text};

/// Enough for a long email.
const MAX_TEXT: usize = 20_000;

const SYSTEM: &str = "\
You turn what the user types or pastes into calendar events and tasks for their personal calendar app. \
The input may be a quick note (\"lunch with Sam thu 12:30\") or a pasted email, message or booking confirmation.

Rules:
- Extract only what the text says. Never invent people, places or details.
- An event happens at a time or on a date (appointments, meetings, bookings, flights, trips, birthdays). \
A task is something the user has to do, optionally by a due date (\"pay rent friday\", \"call mum tomorrow\"). \
When unsure: an event if it has a clock time and involves being somewhere or with someone, a task otherwise.
- Times are wall-clock times in the user's time zone. Timed: YYYY-MM-DDTHH:MM. \
All-day events: start and end are YYYY-MM-DD, and end is the day AFTER the last day.
- Resolve relative dates (\"tomorrow\", \"thu\", \"next week\") from the current date given. A bare weekday means its next occurrence (today counts if the time hasn't passed).
- If the text gives times in another time zone, convert them to the user's zone.
- With no end time: 1 hour for meetings and appointments, 30 minutes for calls, otherwise a sensible length. Use arrival times for flights and trains.
- description: short, useful details from the text (booking reference, address, phone number, who it is with). Empty if there are none.
- location: the place or address if given, else empty.
- calendar: one of the listed calendar ids, only when the text clearly fits that calendar's name; else empty.
- Task due: YYYY-MM-DD or YYYY-MM-DDTHH:MM, or empty. priority: 1 high, 5 medium, 9 low, 0 none (\"!high\", \"urgent\" mean high).
- If the text holds nothing to add, return empty lists.";

#[derive(Deserialize)]
pub struct ParseRequest {
    text: String,
}

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Parsed {
    events: Vec<ParsedEvent>,
    todos: Vec<ParsedTodo>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct ParsedEvent {
    title: String,
    location: String,
    description: String,
    /// A calendar id, or `""` to let the browser pick its default.
    calendar: String,
    all_day: bool,
    start: String,
    end: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct ParsedTodo {
    title: String,
    description: String,
    calendar: String,
    /// `""` for none.
    due: String,
    /// 0 for none.
    priority: u8,
}

fn schema() -> serde_json::Value {
    let string = json!({ "type": "string" });
    json!({
        "type": "object",
        "properties": {
            "events": { "type": "array", "items": {
                "type": "object",
                "properties": {
                    "title": string, "location": string, "description": string, "calendar": string,
                    "all_day": { "type": "boolean" }, "start": string, "end": string
                },
                "required": ["title", "location", "description", "calendar", "all_day", "start", "end"],
                "additionalProperties": false
            }},
            "todos": { "type": "array", "items": {
                "type": "object",
                "properties": {
                    "title": string, "description": string, "calendar": string, "due": string,
                    "priority": { "type": "integer" }
                },
                "required": ["title", "description", "calendar", "due", "priority"],
                "additionalProperties": false
            }}
        },
        "required": ["events", "todos"],
        "additionalProperties": false
    })
}

pub async fn parse(
    State(state): State<AppState>,
    Json(req): Json<ParseRequest>,
) -> Result<Json<Parsed>, AppError> {
    let ai = ai(&state)?;
    check_required(&req.text, MAX_TEXT, "the text")?;
    let calendars = state.caldav.list_calendars().await?;
    let task_lists = if state.tasks {
        format!("Task lists:\n{}\n\n", calendar_lines(&calendars, ComponentKind::Todo))
    } else {
        "Tasks are turned off: put everything in events.\n\n".to_owned()
    };
    let prompt = format!(
        "Now: {}\n\nEvent calendars:\n{}\n\n{}<text>\n{}\n</text>",
        now_text(state.timezone),
        calendar_lines(&calendars, ComponentKind::Event),
        task_lists,
        req.text.trim()
    );
    let parsed: Parsed = ai.claude.json("parse", SYSTEM, prompt, schema(), "low").await?;
    Ok(Json(clean(parsed, &calendars)))
}

/// Keep only what the write API will accept: valid times, known calendars,
/// priorities 0–9, non-empty titles.
fn clean(p: Parsed, calendars: &[Calendar]) -> Parsed {
    let holds = |id: &str, kind| {
        calendars
            .iter()
            .any(|c| c.id == id && c.components.contains(&kind))
    };
    let fmt = |l: Local| match l {
        Local::Date(d) => d.format("%Y-%m-%d").to_string(),
        Local::DateTime(dt) => dt.format("%Y-%m-%dT%H:%M").to_string(),
    };

    let events = p
        .events
        .into_iter()
        .filter_map(|mut e| {
            e.title = e.title.trim().to_owned();
            let start = Local::parse(e.start.trim())?;
            let end = Local::parse(e.end.trim());
            let (start, end) = match (start, end) {
                (Local::Date(s), Some(Local::Date(x))) if x > s => (start, Local::Date(x)),
                (Local::Date(s), _) => (start, Local::Date(s.succ_opt()?)),
                (Local::DateTime(s), Some(Local::DateTime(x))) if x >= s => {
                    (start, Local::DateTime(x))
                }
                (Local::DateTime(s), _) => (start, Local::DateTime(s + TimeDelta::hours(1))),
            };
            e.all_day = matches!(start, Local::Date(_));
            e.start = fmt(start);
            e.end = fmt(end);
            if !holds(&e.calendar, ComponentKind::Event) {
                e.calendar.clear();
            }
            Some(e)
        })
        .collect();

    let todos = p
        .todos
        .into_iter()
        .filter_map(|mut t| {
            t.title = t.title.trim().to_owned();
            if t.title.is_empty() {
                return None;
            }
            t.due = Local::parse(t.due.trim()).map(fmt).unwrap_or_default();
            if t.priority > 9 {
                t.priority = 0;
            }
            if !holds(&t.calendar, ComponentKind::Todo) {
                t.calendar.clear();
            }
            Some(t)
        })
        .collect();

    Parsed { events, todos }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cal(id: &str, kind: ComponentKind) -> Calendar {
        Calendar {
            id: id.into(),
            url: url::Url::parse("http://x/").unwrap(),
            name: id.into(),
            color: None,
            description: None,
            components: vec![kind],
            ctag: None,
        }
    }

    fn event(start: &str, end: &str, calendar: &str) -> ParsedEvent {
        ParsedEvent {
            title: " Lunch ".into(),
            location: String::new(),
            description: String::new(),
            calendar: calendar.into(),
            all_day: false,
            start: start.into(),
            end: end.into(),
        }
    }

    #[test]
    fn repairs_or_drops_what_the_api_would_reject() {
        let cals = [cal("work", ComponentKind::Event), cal("tasks", ComponentKind::Todo)];
        let p = Parsed {
            events: vec![
                event("2026-12-03T12:30", "2026-12-03T13:30", "work"),
                // End before start: becomes an hour long; unknown calendar cleared.
                event("2026-12-03T15:00", "2026-12-03T14:00", "nope"),
                // All-day with a bad end: one day.
                event("2026-12-24", "", "tasks"),
                event("someday", "", ""),
            ],
            todos: vec![
                ParsedTodo {
                    title: "Pay rent".into(),
                    description: String::new(),
                    calendar: "tasks".into(),
                    due: "fri".into(),
                    priority: 12,
                },
                ParsedTodo {
                    title: "  ".into(),
                    description: String::new(),
                    calendar: String::new(),
                    due: String::new(),
                    priority: 0,
                },
            ],
        };
        let c = clean(p, &cals);
        assert_eq!(c.events.len(), 3);
        assert_eq!(c.events[0].title, "Lunch");
        assert_eq!(c.events[0].calendar, "work");
        assert_eq!((c.events[1].start.as_str(), c.events[1].end.as_str()), ("2026-12-03T15:00", "2026-12-03T16:00"));
        assert_eq!(c.events[1].calendar, "");
        assert!(c.events[2].all_day);
        assert_eq!(c.events[2].end, "2026-12-25");
        assert_eq!(c.events[2].calendar, "");
        assert_eq!(c.todos.len(), 1);
        assert_eq!(c.todos[0].due, "");
        assert_eq!(c.todos[0].priority, 0);
    }
}
