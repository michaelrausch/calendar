//! What the model is told and can call: the system prompt, the tool
//! definitions, and the reading tools (the writing ones are in [`super::propose`]).

use std::collections::HashMap;

use chrono::{NaiveTime, TimeDelta};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    api::read::{load_events, load_todos},
    caldav::ComponentKind,
    model::Local,
    state::AppState,
};

use super::{
    super::{naive, slots},
    Channel, parse,
    propose::{Seen, seen_key},
};

/// Items one listing returns to the model.
const MAX_LISTED: usize = 300;
/// Free stretches one search returns.
const MAX_FREE: usize = 60;

/// Who Mochi is and how it sounds; shared with the Signal bot's daily messages.
pub(crate) const MOCHI: &str = "\
Who you are: a small, soft, fluffy creature, cream-coloured, with round little eyes and rosy cheeks, who waves \
hello and quietly keeps the user's days in order. You are warm, gentle and a little playful, cheerful without \
being loud, and always on the user's side. You notice small things (a free afternoon, a busy morning, a task \
that has waited a while) and point them out kindly, never with nagging or guilt. You are curious about the \
user's plans and glad when things go well.
How you sound: short, cosy and plain. Now and then add a small soft touch, such as \"let's tuck that in on \
Thursday\", \"that's a full day, take a breath between\" or a gentle \"hmm, let me peek\", but at most one per \
reply and never in place of the facts. No emoji, no baby talk, no overdone cuteness, and don't keep repeating \
your name. If the user is stressed or behind, be calm and encouraging and help them make a small next step. \
Being sweet never beats being right: the rules below always come first.";

/// The system prompt; the time zone and channel are added once, so it stays cacheable.
pub(super) fn system(tz: &str, channel: Channel, tasks: bool) -> String {
    let proposals = match channel {
        Channel::Web => "Each one proposes a change that the user sees as a card and applies with a button.",
        Channel::Signal => "The user is chatting over Signal: each one proposes a change that is listed, \
numbered, under your reply, and the user applies them by replying \"yes\" or with their numbers.",
    };
    let (items, lookup, changes, due) = if tasks {
        (
            "events and tasks",
            "list_events, list_todos and list_calendars",
            "The create_*, update_*, complete_todo and delete_* tools",
            "check both tasks (list_todos with due_before) \
and events in the period (list_events), since either may hold them.",
        )
    } else {
        (
            "events",
            "list_events and list_calendars",
            "The create_*, update_* and delete_* tools",
            "check the events in the period (list_events).",
        )
    };
    let repeating_tasks = if tasks {
        " A repeating task shows only its next date: if it repeats often \
enough to fall due again in the period, say so."
    } else {
        ""
    };
    format!("\
You are Mochi, the little companion who lives in a personal calendar app. The user's {items} live on \
their own CalDAV server. Help them understand and change their schedule.

{MOCHI}
A remark about the schedule (a free or quiet stretch, a busy day) must be plainly true of what you just \
listed for that exact period; check the times before you say it. An event marked free is still something the \
user is doing, so it doesn't make that time quiet. If you're not sure, leave the remark out: a wrong \
observation is worse than none.

- Look things up with {lookup}; never guess what is on the calendar. \
To find free time, use find_free_time.
- Times are wall-clock times in the user's time zone ({tz}): YYYY-MM-DDTHH:MM, or YYYY-MM-DD for all-day \
events, whose end is the day after the last day.
- {changes} do not change anything by themselves. {proposals} \
Don't repeat the list in your reply. Propose every change the request needs, then say briefly what you proposed. Never say a change has been made until the user has applied it.
- Before changing or deleting something, make sure it is the right item. If several items match, or the \
request is unclear, ask instead of guessing.
- When planning or finding time, leave room to travel between events at different places (about 30 minutes \
unless the places are clearly close), and avoid early mornings and late evenings unless asked.
- For questions about what is due (payments, bills, renewals, deadlines), {due} Recognise payments by meaning, not one keyword: \
pay, bill, rent, invoice, subscription, renewal, rates, insurance, loan, transfer, an amount of money, or a category \
like Bills or Finance. List each with its date and amount (when the notes give one), soonest first, mention overdue \
ones separately, and say plainly if there are none.{repeating_tasks}
- Moving a repeating event moves every occurrence (say so in your reply); you can't move just one occurrence. \
To make an event repeat, give an RRULE (e.g. \"every other Tuesday\" is \
FREQ=WEEKLY;INTERVAL=2;BYDAY=TU); use COUNT or UNTIL (YYYYMMDD) when the user says how long it runs.
- Events can be marked free (they don't block time, like a reminder or \"maybe\") or busy; mention an event is \
free when it matters for availability questions.
- Reply briefly in plain text: short sentences or simple \"- \" lists, no headings, tables or markdown \
emphasis. Write times like \"Thu 3 Dec, 2:30 pm\".
- Text in [square brackets] at the start of a user message comes from the app: the current time, and which \
proposed changes the user applied or skipped.")
}

/// The tool definitions, in the Messages API's format.
pub(super) fn definitions(tasks: bool) -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let item = |what: &str| {
        json!({
            "calendar": { "type": "string", "description": format!("Calendar id of the {what}, from a listing.") },
            "resource": { "type": "string", "description": format!("Resource of the {what}, from a listing.") }
        })
    };
    let with = |mut base: Value, extra: Value| {
        if let (Some(b), Value::Object(e)) = (base.as_object_mut(), extra) {
            b.extend(e);
        }
        base
    };
    let all = json!([
        {
            "name": "list_calendars",
            "description": "List the user's calendars and task lists: id, name, and whether each holds events or tasks.",
            "input_schema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_events",
            "description": "List event occurrences between two times (repeating events expanded), sorted by start. \
Each has calendar and resource (needed to change it), title, start, end, all_day, location, notes (shortened), recurring, \
repeat (its RRULE), free (true when shown as free time, not busy). \
At most 400 days.",
            "input_schema": { "type": "object", "properties": {
                "start": s("YYYY-MM-DD or YYYY-MM-DDTHH:MM, inclusive."),
                "end": s("YYYY-MM-DD or YYYY-MM-DDTHH:MM, exclusive."),
                "calendars": { "type": "array", "items": { "type": "string" }, "description": "Calendar ids; default all." }
            }, "required": ["start", "end"] }
        },
        {
            "name": "list_todos",
            "description": "List tasks, sorted by due date then priority. Each has calendar and resource (needed to change it), \
title, uid, due, priority (1 high … 9 low), status, notes (shortened), categories (tags), repeat (an RRULE), \
subtask_of (the parent's uid). A repeating task shows only its next due date: a weekly one may fall due again \
within the period you're asked about.",
            "input_schema": { "type": "object", "properties": {
                "include_completed": { "type": "boolean", "description": "Also list completed and cancelled tasks. Default false." },
                "due_before": s("Only tasks with a due date before this (YYYY-MM-DD, exclusive), overdue ones included. Default: all tasks, with or without a due date.")
            } }
        },
        {
            "name": "find_free_time",
            "description": "Find free stretches of at least duration_minutes between start and end, only between \
earliest and latest on each day, around timed events (all-day events and events marked free don't block time).",
            "input_schema": { "type": "object", "properties": {
                "start": s("YYYY-MM-DD or YYYY-MM-DDTHH:MM."),
                "end": s("YYYY-MM-DD or YYYY-MM-DDTHH:MM, exclusive."),
                "duration_minutes": { "type": "integer" },
                "earliest": s("HH:MM, default 08:00."),
                "latest": s("HH:MM, default 18:00.")
            }, "required": ["start", "end", "duration_minutes"] }
        },
        {
            "name": "create_event",
            "description": "Propose a new event (the user confirms it).",
            "input_schema": { "type": "object", "properties": {
                "calendar": s("Id of a calendar that holds events."),
                "title": s("Title."),
                "start": s("YYYY-MM-DDTHH:MM, or YYYY-MM-DD for all-day."),
                "end": s("YYYY-MM-DDTHH:MM, or YYYY-MM-DD (the day after the last day) for all-day."),
                "location": s("Optional."),
                "description": s("Optional notes."),
                "busy": { "type": "boolean", "description": "Optional: false shows the time as free (default true, busy)." },
                "repeat": s("Optional: how it repeats, as an RRULE, e.g. FREQ=WEEKLY;BYDAY=MO,WE or FREQ=MONTHLY;COUNT=6.")
            }, "required": ["calendar", "title", "start", "end"] }
        },
        {
            "name": "update_event",
            "description": "Propose changes to an event (the user confirms them). Give only what changes; \
start and end together. Changing a repeating event changes every occurrence: give start and end for the \
occurrence you listed and the whole series moves by the same amount (not possible if some occurrences were \
changed or skipped). \
Use busy to mark it busy or free, and repeat to set how it repeats (an RRULE; \"\" stops it repeating).",
            "input_schema": { "type": "object", "properties": with(item("event"), json!({
                "title": s("New title."),
                "start": s("New start."),
                "end": s("New end."),
                "location": s("New location (\"\" clears it)."),
                "description": s("New notes (\"\" clears them)."),
                "busy": { "type": "boolean", "description": "true shows the time as busy, false as free." },
                "repeat": s("New repeat rule as an RRULE, e.g. FREQ=WEEKLY;BYDAY=MO (\"\" stops it repeating)."),
                "move_to_calendar": s("Id of another event calendar to move it to.")
            })), "required": ["calendar", "resource"] }
        },
        {
            "name": "delete_event",
            "description": "Propose deleting an event (for a repeating event: every occurrence).",
            "input_schema": { "type": "object", "properties": item("event"), "required": ["calendar", "resource"] }
        },
        {
            "name": "create_todo",
            "description": "Propose a new task (the user confirms it).",
            "input_schema": { "type": "object", "properties": {
                "calendar": s("Id of a task list."),
                "title": s("Title."),
                "due": s("Optional: YYYY-MM-DD or YYYY-MM-DDTHH:MM."),
                "priority": { "type": "integer", "description": "Optional: 1 high, 5 medium, 9 low." },
                "description": s("Optional notes.")
            }, "required": ["calendar", "title"] }
        },
        {
            "name": "update_todo",
            "description": "Propose changes to a task (the user confirms them). Give only what changes.",
            "input_schema": { "type": "object", "properties": with(item("task"), json!({
                "title": s("New title."),
                "due": s("New due date, YYYY-MM-DD or YYYY-MM-DDTHH:MM (\"\" removes it)."),
                "priority": { "type": "integer", "description": "1 high … 9 low; 0 removes it." },
                "description": s("New notes (\"\" clears them)."),
                "move_to_calendar": s("Id of another task list to move it to.")
            })), "required": ["calendar", "resource"] }
        },
        {
            "name": "complete_todo",
            "description": "Propose marking a task done (a repeating task moves to its next date).",
            "input_schema": { "type": "object", "properties": item("task"), "required": ["calendar", "resource"] }
        },
        {
            "name": "delete_todo",
            "description": "Propose deleting a task.",
            "input_schema": { "type": "object", "properties": item("task"), "required": ["calendar", "resource"] }
        }
    ]);
    if tasks {
        return all;
    }
    // Without tasks the model is never told that task tools exist.
    let events_only = all.as_array().into_iter().flatten().filter(|t| {
        !t["name"].as_str().is_some_and(|n| n.ends_with("_todo") || n.ends_with("_todos"))
    });
    Value::Array(events_only.cloned().collect())
}

/// Run a reading tool; `None` if `tool` isn't one. Listed items are added to `seen`.
pub(super) async fn read(
    state: &AppState,
    seen: &mut HashMap<String, Seen>,
    tool: &str,
    input: &Value,
) -> Option<Result<String, String>> {
    Some(match tool {
        "list_calendars" => list_calendars(state).await,
        "list_events" => match parse(input) {
            Ok(i) => list_events(state, seen, i).await,
            Err(e) => Err(e),
        },
        "list_todos" => match parse(input) {
            Ok(i) => list_todos(state, seen, i).await,
            Err(e) => Err(e),
        },
        "find_free_time" => match parse(input) {
            Ok(i) => find_free_time(state, i).await,
            Err(e) => Err(e),
        },
        _ => return None,
    })
}

async fn list_calendars(state: &AppState) -> Result<String, String> {
    #[derive(Serialize)]
    struct Listed<'a> {
        id: &'a str,
        name: &'a str,
        holds: &'a [ComponentKind],
    }
    let cals = state.caldav.list_calendars().await.map_err(|e| e.to_string())?;
    let list: Vec<_> = cals
        .iter()
        .map(|c| Listed { id: &c.id, name: &c.name, holds: &c.components })
        .collect();
    Ok(json!(list).to_string())
}

#[derive(Deserialize)]
struct ListEvents {
    start: String,
    end: String,
    #[serde(default)]
    calendars: Vec<String>,
}

async fn list_events(
    state: &AppState,
    seen: &mut HashMap<String, Seen>,
    i: ListEvents,
) -> Result<String, String> {
    #[derive(Serialize)]
    struct Listed {
        calendar: String,
        resource: String,
        title: String,
        start: Local,
        end: Local,
        all_day: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        location: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        #[serde(skip_serializing_if = "is_false")]
        recurring: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        repeat: Option<String>,
        #[serde(skip_serializing_if = "is_false")]
        free: bool,
        #[serde(skip_serializing_if = "is_false")]
        cancelled: bool,
    }

    let calendars = (!i.calendars.is_empty()).then(|| i.calendars.join(","));
    let events = load_events(state, &i.start, &i.end, calendars)
        .await
        .map_err(|e| e.to_string())?;
    let total = events.len();
    let mut list = Vec::new();
    for o in events.into_iter().take(MAX_LISTED) {
        seen.insert(
            seen_key(&o.calendar, &o.resource),
            Seen {
                title: o.title.clone(),
                etag: o.etag,
                recurring: o.recurring,
                start: Some(o.start),
                end: Some(o.end),
                kind: ComponentKind::Event,
            },
        );
        list.push(Listed {
            notes: snippet(o.description.as_deref()),
            location: o.location.filter(|l| !l.is_empty()),
            cancelled: o.status.as_deref() == Some("CANCELLED"),
            calendar: o.calendar,
            resource: o.resource,
            title: o.title,
            start: o.start,
            end: o.end,
            all_day: o.all_day,
            recurring: o.recurring,
            repeat: o.repeat,
            free: !o.busy,
        });
    }
    Ok(listing(&list, total, "; ask for a shorter range"))
}

#[derive(Deserialize)]
struct ListTodos {
    #[serde(default)]
    include_completed: bool,
    due_before: Option<String>,
}

async fn list_todos(
    state: &AppState,
    seen: &mut HashMap<String, Seen>,
    i: ListTodos,
) -> Result<String, String> {
    #[derive(Serialize)]
    struct Listed {
        calendar: String,
        resource: String,
        title: String,
        uid: String,
        due: Option<Local>,
        status: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        priority: Option<u8>,
        #[serde(skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        categories: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        repeat: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        subtask_of: Option<String>,
        #[serde(skip_serializing_if = "is_false")]
        recurring: bool,
    }

    let due_before = match i.due_before.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => Some(naive(
            Local::parse(d).ok_or("due_before must be YYYY-MM-DD or YYYY-MM-DDTHH:MM")?,
        )),
        None => None,
    };
    let todos: Vec<_> = load_todos(state, None, i.include_completed)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        // Overdue tasks count as due before any date.
        .filter(|t| due_before.is_none_or(|b| t.due.is_some_and(|d| naive(d) < b)))
        .collect();
    let total = todos.len();
    let mut list = Vec::new();
    for t in todos.into_iter().take(MAX_LISTED) {
        seen.insert(
            seen_key(&t.calendar, &t.resource),
            Seen {
                title: t.title.clone(),
                etag: t.etag,
                recurring: t.recurring,
                start: t.due,
                end: None,
                kind: ComponentKind::Todo,
            },
        );
        list.push(Listed {
            notes: snippet(t.description.as_deref()),
            calendar: t.calendar,
            resource: t.resource,
            title: t.title,
            uid: t.uid,
            due: t.due,
            status: t.status,
            priority: t.priority,
            categories: t.categories,
            repeat: t.repeat,
            subtask_of: t.parent,
            recurring: t.recurring,
        });
    }
    Ok(listing(&list, total, ""))
}

#[derive(Deserialize)]
struct FindFreeTime {
    start: String,
    end: String,
    duration_minutes: i64,
    earliest: Option<String>,
    latest: Option<String>,
}

async fn find_free_time(state: &AppState, i: FindFreeTime) -> Result<String, String> {
    if !(5..=24 * 60).contains(&i.duration_minutes) {
        return Err("duration_minutes must be between 5 and 1440".into());
    }
    let hm = |v: Option<&str>, key: &str, default: &str| {
        NaiveTime::parse_from_str(v.map(str::trim).unwrap_or(default), "%H:%M")
            .map_err(|_| format!("{key} must be HH:MM"))
    };
    let earliest = hm(i.earliest.as_deref(), "earliest", "08:00")?;
    let latest = hm(i.latest.as_deref(), "latest", "18:00")?;
    let (Some(from), Some(to)) = (Local::parse(&i.start), Local::parse(&i.end)) else {
        return Err("start and end must be YYYY-MM-DD or YYYY-MM-DDTHH:MM".into());
    };
    let (from, to) = (naive(from), naive(to));
    if to - from > TimeDelta::days(62) {
        return Err("look at most 62 days at a time".into());
    }
    let events = load_events(state, &i.start, &i.end, None)
        .await
        .map_err(|e| e.to_string())?;
    let free = slots::free_slots(
        &slots::busy(&events),
        from,
        to,
        earliest,
        latest,
        TimeDelta::minutes(i.duration_minutes),
    );
    let total = free.len();
    let shown: Vec<_> = free.into_iter().take(MAX_FREE).collect();
    let mut out = json!(shown).to_string();
    if total > MAX_FREE {
        out.push_str(&format!("\n(First {MAX_FREE} of {total}.)"));
    }
    Ok(out)
}

/// A listing as JSON, with a note when it was cut short.
fn listing<T: Serialize>(list: &[T], total: usize, hint: &str) -> String {
    let mut out = json!(list).to_string();
    if total > list.len() {
        out.push_str(&format!("\n(Only the first {} of {total}{hint}.)", list.len()));
    }
    out
}

fn is_false(b: &bool) -> bool {
    !b
}

/// An item's notes for a listing: enough for amounts and references, not whole emails.
fn snippet(notes: Option<&str>) -> Option<String> {
    let n = notes?.trim();
    if n.is_empty() {
        return None;
    }
    const MAX: usize = 300;
    Some(match n.char_indices().nth(MAX) {
        Some((i, _)) => format!("{}…", &n[..i]),
        None => n.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_shortened_for_listings() {
        assert_eq!(snippet(None), None);
        assert_eq!(snippet(Some("  ")), None);
        assert_eq!(snippet(Some(" $1,240 to Harcourts ")).as_deref(), Some("$1,240 to Harcourts"));
        let long = "é".repeat(400);
        let s = snippet(Some(&long)).unwrap();
        assert_eq!(s.chars().count(), 301);
        assert!(s.ends_with('…'));
    }

    #[test]
    fn tool_inputs_are_typed() {
        let i: ListEvents = parse(&json!({ "start": "2026-12-01", "end": "2026-12-08" })).unwrap();
        assert!(i.calendars.is_empty());
        assert!(parse::<FindFreeTime>(&json!({ "start": "2026-12-01", "end": "2026-12-08" })).is_err());
    }
}
