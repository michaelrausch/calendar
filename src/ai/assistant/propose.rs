//! The writing tools: each checks its input and describes a change for the
//! user to apply. The change is the write API's own request body, checked with
//! the API's own functions, so a card that shows here is one the API accepts.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    api::write::{CompleteBody, EventPatch, NewEvent, TodoPatch},
    caldav::{Calendar, ComponentKind},
    edit::{EditError, parse_local},
    events::edit::{EventFields, Times},
    model::Local,
    todos::edit::TodoFields,
};

use super::{
    super::{local_text, span_text},
    parse,
};

/// What the model has listed of an item: what a proposal may refer to.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub title: String,
    pub etag: Option<String>,
    pub recurring: bool,
    /// Event times; a task's due date as `start`.
    pub start: Option<Local>,
    pub end: Option<Local>,
    pub kind: ComponentKind,
}

impl Seen {
    fn span(&self) -> Option<String> {
        Some(span_text(self.start?, self.end?))
    }

    fn due(&self) -> Option<String> {
        self.start.map(|d| format!("Due {}", local_text(d)))
    }
}

/// The write API call a proposal makes, with its body.
#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "body", rename_all = "snake_case")]
pub(super) enum Change {
    CreateEvent(NewEvent),
    UpdateEvent(EventPatch),
    DeleteEvent,
    CreateTodo(TodoFields),
    UpdateTodo(TodoPatch),
    CompleteTodo(CompleteBody),
    DeleteTodo,
}

/// A proposed change, as the browser shows and applies it.
#[derive(Debug, Serialize)]
pub(super) struct Proposal {
    /// One line for the model, e.g. "“Standup” (Fri 4 Dec, 09:00–09:15): move to …".
    #[serde(skip)]
    pub summary: String,
    /// For the card: the item's title, …
    pub title: String,
    /// … its time now (or the new event's time, or a task's due date), …
    pub when: Option<String>,
    /// … what changes ("Move to Mon 7 Dec, 09:00–09:15"), …
    pub changes: Vec<String>,
    /// … and the name of its calendar.
    pub calendar_name: String,
    pub calendar: String,
    pub resource: Option<String>,
    pub etag: Option<String>,
    #[serde(flatten)]
    pub change: Change,
}

/// What a proposal says about itself, before the calendar and item are added.
struct Described {
    summary: String,
    title: String,
    when: Option<String>,
    changes: Vec<String>,
}

/// The writing tools.
pub(super) const TOOLS: [&str; 7] = [
    "create_event",
    "update_event",
    "delete_event",
    "create_todo",
    "update_todo",
    "complete_todo",
    "delete_todo",
];

/// Every writing tool names a calendar; all but the create_* tools name an item in it.
#[derive(Deserialize)]
struct Target {
    calendar: String,
    resource: Option<String>,
}

/// Check a proposed change and describe it.
pub(super) fn propose(
    seen: &HashMap<String, Seen>,
    calendars: &[Calendar],
    tool: &str,
    input: &Value,
) -> Result<Proposal, String> {
    let kind = if tool.ends_with("_event") { ComponentKind::Event } else { ComponentKind::Todo };
    let lists = Lists { all: calendars, kind };
    let target: Target = parse(input)?;
    let calendar_name = lists.name(&target.calendar)?;

    let mut item = None;
    let (change, d) = match tool {
        "create_event" => create_event(parse(input)?, &calendar_name)?,
        "create_todo" => create_todo(parse(input)?, &calendar_name)?,
        _ => {
            let resource = target.resource.clone().ok_or("resource is required")?;
            let found = seen
                .get(&seen_key(&target.calendar, &resource))
                .filter(|s| s.kind == kind)
                .ok_or_else(|| {
                    let (what, list) = match kind {
                        ComponentKind::Event => ("event", "list_events"),
                        ComponentKind::Todo => ("task", "list_todos"),
                    };
                    format!("no {what} {}/{resource} has been listed; use {list} first", target.calendar)
                })?;
            let from = &target.calendar;
            let described = match tool {
                "update_event" => update_event(parse(input)?, found, &lists, from)?,
                "delete_event" => delete_event(found),
                "update_todo" => update_todo(parse(input)?, found, &lists, from)?,
                "complete_todo" => complete_todo(found),
                "delete_todo" => delete_todo(found),
                _ => return Err(format!("unknown tool {tool}")),
            };
            item = Some((resource, found.etag.clone()));
            described
        }
    };

    let (resource, etag) = item.unzip();
    Ok(Proposal {
        summary: d.summary,
        title: if d.title.is_empty() { "Untitled".into() } else { d.title },
        when: d.when,
        changes: d.changes.iter().map(|c| capitalized(c)).collect(),
        calendar_name,
        calendar: target.calendar,
        resource,
        etag: etag.flatten(),
        change,
    })
}

/// How listings and proposals name an item.
pub(super) fn seen_key(calendar: &str, resource: &str) -> String {
    format!("{calendar}/{resource}")
}

// ---- events ----

#[derive(Deserialize)]
struct EventInput {
    title: String,
    start: String,
    end: String,
    location: Option<String>,
    description: Option<String>,
    busy: Option<bool>,
    repeat: Option<String>,
}

/// "daily", "every 2 weeks on MO, TH" … for a proposal's summary; the raw rule when it's richer.
fn repeat_text(rule: &str) -> String {
    let rule = crate::edit::clean_rule(rule);
    let part = |k: &str| {
        rule.split(';')
            .find_map(|p| p.strip_prefix(k).and_then(|v| v.strip_prefix('=')))
    };
    let Some(unit) = part("FREQ").and_then(|f| match f {
        "DAILY" => Some("day"),
        "WEEKLY" => Some("week"),
        "MONTHLY" => Some("month"),
        "YEARLY" => Some("year"),
        _ => None,
    }) else {
        return format!("repeats ({rule})");
    };
    let n: u32 = part("INTERVAL").and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut out = if n <= 1 { format!("every {unit}") } else { format!("every {n} {unit}s") };
    if let Some(days) = part("BYDAY") {
        out.push_str(&format!(" on {}", days.replace(',', ", ")));
    }
    if rule.split(';').any(|p| p.starts_with("COUNT=") || p.starts_with("UNTIL=")) {
        out.push_str(" (ends)");
    }
    out
}

fn create_event(i: EventInput, calendar_name: &str) -> Result<(Change, Described), String> {
    let title = given(Some(i.title)).ok_or("title is required")?;
    let times = times(&i.start, &i.end)?;
    let body = NewEvent {
        fields: EventFields {
            title: Some(title.clone()),
            location: given(i.location),
            description: given(i.description),
            busy: i.busy.filter(|b| !b),
            repeat: given(i.repeat),
        },
        start: i.start.trim().to_owned(),
        end: i.end.trim().to_owned(),
    };
    body.fields.validate().map_err(text)?;
    let when = span_text(times.start, times.end);
    let mut changes: Vec<String> = body.fields.location.iter().map(|l| format!("at {l}")).collect();
    changes.extend(body.fields.repeat.iter().map(|r| repeat_text(r)));
    if body.fields.busy == Some(false) {
        changes.push("shown as free".into());
    }
    let d = Described {
        summary: format!("Create {} · {when} · {calendar_name}", quoted(&title)),
        title,
        when: Some(when),
        changes,
    };
    Ok((Change::CreateEvent(body), d))
}

#[derive(Deserialize)]
struct EventChanges {
    title: Option<String>,
    start: Option<String>,
    end: Option<String>,
    location: Option<String>,
    description: Option<String>,
    busy: Option<bool>,
    repeat: Option<String>,
    move_to_calendar: Option<String>,
}

fn update_event(
    i: EventChanges,
    seen: &Seen,
    lists: &Lists,
    from: &str,
) -> Result<(Change, Described), String> {
    let mut changes = Vec::new();
    let title = given(i.title);
    if let Some(t) = &title {
        changes.push(format!("rename to {}", quoted(t)));
    }
    let (start, end) = (given(i.start), given(i.end));
    let mut occurrence = None;
    if let Some(t) = Times::parse_pair(start.as_deref(), end.as_deref()).map_err(text)? {
        if seen.recurring {
            // The times are for the occurrence the assistant listed; the series moves with it.
            let Some(from) = seen.start else {
                return Err("list the event first, so I know which occurrence to move".into());
            };
            occurrence = serde_json::to_value(from).ok().and_then(|v| v.as_str().map(str::to_owned));
            changes.push(format!("move every occurrence: this one to {}", span_text(t.start, t.end)));
        } else {
            changes.push(format!("move to {}", span_text(t.start, t.end)));
        }
    }
    let location = trimmed(i.location);
    if let Some(l) = &location {
        changes.push(if l.is_empty() { "remove the location".into() } else { format!("location “{l}”") });
    }
    let description = trimmed(i.description);
    if let Some(d) = &description {
        changes.push(notes_change(d));
    }
    let busy = i.busy;
    if let Some(b) = busy {
        changes.push(if b { "show as busy".into() } else { "show as free".into() });
    }
    let repeat = trimmed(i.repeat);
    if let Some(r) = &repeat {
        changes.push(if r.is_empty() { "stop repeating".into() } else { repeat_text(r) });
    }
    let calendar = lists.move_to(from, i.move_to_calendar)?;
    if let Some((name, _)) = &calendar {
        changes.push(format!("move to the {name} calendar"));
    }
    if changes.is_empty() {
        return Err("nothing to change".into());
    }

    let body = EventPatch {
        fields: EventFields { title, location, description, busy, repeat },
        start,
        end,
        occurrence,
        calendar: calendar.map(|(_, id)| id),
    };
    body.fields.validate().map_err(text)?;
    let when = seen.span();
    let d = Described {
        summary: format!("{}{}: {}", quoted(&seen.title), in_brackets(&when), changes.join(", ")),
        title: seen.title.clone(),
        when,
        changes,
    };
    Ok((Change::UpdateEvent(body), d))
}

fn delete_event(seen: &Seen) -> (Change, Described) {
    let when = seen.span();
    let every = if seen.recurring { ", every occurrence" } else { "" };
    let d = Described {
        summary: format!("Delete {}{}{every}", quoted(&seen.title), in_brackets(&when)),
        title: seen.title.clone(),
        when,
        changes: seen.recurring.then(|| "every occurrence".to_owned()).into_iter().collect(),
    };
    (Change::DeleteEvent, d)
}

// ---- tasks ----

#[derive(Deserialize)]
struct TodoInput {
    title: String,
    due: Option<String>,
    priority: Option<u8>,
    description: Option<String>,
}

fn create_todo(i: TodoInput, calendar_name: &str) -> Result<(Change, Described), String> {
    let title = given(Some(i.title)).ok_or("title is required")?;
    let body = TodoFields {
        title: Some(title.clone()),
        due: given(i.due),
        priority: i.priority.filter(|p| *p > 0),
        description: given(i.description),
        ..TodoFields::default()
    };
    let due = body.validate().map_err(text)?.flatten();
    let mut summary = format!("Add task {}", quoted(&title));
    if let Some(d) = due {
        summary.push_str(&format!(" · due {}", local_text(d)));
    }
    summary.push_str(&format!(" · {calendar_name}"));
    let changes = body
        .priority
        .filter(|p| *p <= 4)
        .map(|_| "high priority".to_owned())
        .into_iter()
        .collect();
    let d = Described {
        summary,
        title,
        when: due.map(|d| format!("Due {}", local_text(d))),
        changes,
    };
    Ok((Change::CreateTodo(body), d))
}

#[derive(Deserialize)]
struct TodoChanges {
    title: Option<String>,
    due: Option<String>,
    priority: Option<u8>,
    description: Option<String>,
    move_to_calendar: Option<String>,
}

fn update_todo(
    i: TodoChanges,
    seen: &Seen,
    lists: &Lists,
    from: &str,
) -> Result<(Change, Described), String> {
    let fields = TodoFields {
        title: given(i.title),
        due: trimmed(i.due),
        priority: i.priority,
        description: trimmed(i.description),
        ..TodoFields::default()
    };
    let due = fields.validate().map_err(text)?;

    let mut changes = Vec::new();
    if let Some(t) = &fields.title {
        changes.push(format!("rename to {}", quoted(t)));
    }
    match due {
        Some(Some(d)) => changes.push(format!("due {}", local_text(d))),
        Some(None) => changes.push("remove the due date".into()),
        None => {}
    }
    if let Some(p) = fields.priority {
        changes.push(
            match p {
                0 => "no priority",
                1..=4 => "high priority",
                5 => "medium priority",
                _ => "low priority",
            }
            .into(),
        );
    }
    if let Some(d) = &fields.description {
        changes.push(notes_change(d));
    }
    let calendar = lists.move_to(from, i.move_to_calendar)?;
    if let Some((name, _)) = &calendar {
        changes.push(format!("move to {name}"));
    }
    if changes.is_empty() {
        return Err("nothing to change".into());
    }

    let body = TodoPatch { fields, calendar: calendar.map(|(_, id)| id) };
    let d = Described {
        summary: format!("Task {}: {}", quoted(&seen.title), changes.join(", ")),
        title: seen.title.clone(),
        when: seen.due(),
        changes,
    };
    Ok((Change::UpdateTodo(body), d))
}

fn complete_todo(seen: &Seen) -> (Change, Described) {
    let d = Described {
        summary: format!("Mark {} done", quoted(&seen.title)),
        title: seen.title.clone(),
        when: seen.due(),
        changes: seen
            .recurring
            .then(|| "repeats: moves to its next date".to_owned())
            .into_iter()
            .collect(),
    };
    (Change::CompleteTodo(CompleteBody { done: true }), d)
}

fn delete_todo(seen: &Seen) -> (Change, Described) {
    let d = Described {
        summary: format!("Delete task {}", quoted(&seen.title)),
        title: seen.title.clone(),
        when: seen.due(),
        changes: Vec::new(),
    };
    (Change::DeleteTodo, d)
}

// ---- helpers ----

/// The calendars a proposal may use: those that hold its kind of item.
struct Lists<'a> {
    all: &'a [Calendar],
    kind: ComponentKind,
}

impl Lists<'_> {
    /// The name of calendar `id`, if it can hold this kind of item.
    fn name(&self, id: &str) -> Result<String, String> {
        let c = self
            .all
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(|| format!("there is no calendar {id:?}; use list_calendars"))?;
        if !c.components.contains(&self.kind) {
            let what = match self.kind {
                ComponentKind::Event => "events",
                ComponentKind::Todo => "tasks",
            };
            return Err(format!("{} doesn't hold {what}", c.name));
        }
        Ok(c.name.clone())
    }

    /// `(name, id)` of the calendar to move an item to, unless that's where it is.
    fn move_to(&self, from: &str, to: Option<String>) -> Result<Option<(String, String)>, String> {
        match given(to).filter(|t| t != from) {
            Some(id) => Ok(Some((self.name(&id)?, id))),
            None => Ok(None),
        }
    }
}

fn text(e: EditError) -> String {
    e.0
}

fn times(start: &str, end: &str) -> Result<Times, String> {
    Times::new(parse_local(start.trim()).map_err(text)?, parse_local(end.trim()).map_err(text)?)
        .map_err(text)
}

/// Trimmed; `""` is kept, since for some fields it clears them.
fn trimmed(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_owned())
}

/// Trimmed, and `None` when blank.
fn given(s: Option<String>) -> Option<String> {
    trimmed(s).filter(|s| !s.is_empty())
}

fn notes_change(notes: &str) -> String {
    if notes.is_empty() { "clear the notes" } else { "update the notes" }.into()
}

fn in_brackets(when: &Option<String>) -> String {
    when.as_ref().map(|w| format!(" ({w})")).unwrap_or_default()
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn quoted(title: &str) -> String {
    format!("“{}”", if title.is_empty() { "Untitled" } else { title })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cal(id: &str, kind: ComponentKind) -> Calendar {
        Calendar {
            id: id.into(),
            url: url::Url::parse("http://x/").unwrap(),
            name: id.to_uppercase(),
            color: None,
            description: None,
            components: vec![kind],
            ctag: None,
        }
    }

    fn seen() -> HashMap<String, Seen> {
        HashMap::from([(
            seen_key("home", "standup.ics"),
            Seen {
                title: "Standup".into(),
                etag: Some("\"e1\"".into()),
                recurring: false,
                start: Local::parse("2026-12-04T09:00"),
                end: Local::parse("2026-12-04T09:15"),
                kind: ComponentKind::Event,
            },
        )])
    }

    #[test]
    fn proposals_are_checked_and_described() {
        let cals = [cal("home", ComponentKind::Event), cal("work", ComponentKind::Event), cal("tasks", ComponentKind::Todo)];
        let seen = seen();

        let a = propose(&seen, &cals, "update_event", &json!({
            "calendar": "home", "resource": "standup.ics",
            "start": "2026-12-07T09:00", "end": "2026-12-07T09:15", "move_to_calendar": "work"
        }))
        .unwrap();
        assert_eq!(a.etag.as_deref(), Some("\"e1\""));
        let sent = serde_json::to_value(&a).unwrap();
        assert_eq!(sent["kind"], "update_event");
        assert_eq!(sent["body"], json!({ "start": "2026-12-07T09:00", "end": "2026-12-07T09:15", "calendar": "work" }));
        assert!(sent.get("summary").is_none());
        assert_eq!(
            a.summary,
            "“Standup” (Fri 4 Dec, 09:00–09:15): move to Mon 7 Dec, 09:00–09:15, move to the WORK calendar"
        );
        assert_eq!(a.title, "Standup");
        assert_eq!(a.when.as_deref(), Some("Fri 4 Dec, 09:00–09:15"));
        assert_eq!(a.changes, ["Move to Mon 7 Dec, 09:00–09:15", "Move to the WORK calendar"]);
        assert_eq!(a.calendar_name, "HOME");

        // Not listed yet.
        assert!(propose(&seen, &cals, "delete_event", &json!({ "calendar": "home", "resource": "other.ics" })).is_err());
        // A task list can't hold events.
        assert!(propose(&seen, &cals, "create_event", &json!({
            "calendar": "tasks", "title": "x", "start": "2026-12-07T09:00", "end": "2026-12-07T10:00"
        })).is_err());
        // End before start.
        assert!(propose(&seen, &cals, "create_event", &json!({
            "calendar": "home", "title": "x", "start": "2026-12-07T09:00", "end": "2026-12-07T08:00"
        })).is_err());
        // The API's own checks apply: a title over the limit is refused here, not when applied.
        assert!(propose(&seen, &cals, "create_event", &json!({
            "calendar": "home", "title": "x".repeat(2_000), "start": "2026-12-07T09:00", "end": "2026-12-07T10:00"
        })).is_err());

        let t = propose(&seen, &cals, "create_todo", &json!({
            "calendar": "tasks", "title": "Book flights", "due": "2026-12-10", "priority": 1
        }))
        .unwrap();
        assert_eq!(t.summary, "Add task “Book flights” · due Thu 10 Dec · TASKS");
        assert_eq!(serde_json::to_value(&t).unwrap()["body"], json!({ "title": "Book flights", "due": "2026-12-10", "priority": 1 }));
        assert!(propose(&seen, &cals, "create_todo", &json!({ "calendar": "tasks", "title": "x", "priority": 12 })).is_err());

        let d = propose(&seen, &cals, "delete_event", &json!({ "calendar": "home", "resource": "standup.ics" })).unwrap();
        assert_eq!(serde_json::to_value(&d).unwrap()["kind"], "delete_event");
        assert_eq!(d.change, Change::DeleteEvent);
    }
}
