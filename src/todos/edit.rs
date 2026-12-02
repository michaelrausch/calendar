//! Creating, editing and completing VTODOs.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::{
    edit::{
        EditError, MAX_DESCRIPTION, MAX_TITLE, PRODID, check_len, ensure_vtimezone, invalid,
        parse_local, touch,
    },
    ical::{
        Component, Property, escape_text, new_calendar,
        time::{TzResolver, When, date_of, format_utc, localize, parse_when},
    },
    model::Local,
    recurrence,
    todos::read::{is_parent_link, relative_trigger},
};

/// Task fields. `None` leaves a field alone; for `due` and `description` an
/// empty string clears it, and `priority: 0` clears the priority.
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
pub struct TodoFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM` in the configured zone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    /// 1 (highest) … 9 (lowest).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u8>,
    /// How the task repeats, as an RRULE value (`FREQ=WEEKLY;BYDAY=MO`);
    /// `""` stops it repeating. Needs a due date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
    /// Tags (CATEGORIES), replacing the task's; `[]` removes them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<String>>,
    /// UID of the task this is a subtask of (RELATED-TO); `""` makes it top-level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Reminders in minutes before the due time (negative: after it), replacing
    /// the task's due-relative reminders; `[]` removes them. Needs a due date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reminders: Option<Vec<i32>>,
}

const MAX_TAGS: usize = 20;
const MAX_TAG_LEN: usize = 50;
const MAX_REMINDERS: usize = 5;
/// The longest parent UID accepted.
const MAX_UID: usize = 255;
/// Four weeks, in minutes.
const MAX_REMINDER_OFFSET: i32 = 4 * 7 * 24 * 60;

impl TodoFields {
    /// Check the fields; returns the due date as parsed (`Some(None)`: remove it).
    pub(crate) fn validate(&self) -> Result<Option<Option<Local>>, EditError> {
        check_len(self.title.as_deref(), MAX_TITLE, "the title")?;
        check_len(self.description.as_deref(), MAX_DESCRIPTION, "the notes")?;
        if self.priority.is_some_and(|p| p > 9) {
            return invalid("priority must be between 0 (none) and 9");
        }
        match self.due.as_deref() {
            None => Ok(None),
            Some("") => Ok(Some(None)),
            Some(v) => parse_local(v).map(|l| Some(Some(l))),
        }
    }
}

/// What completing (or reopening) a task did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Completion {
    Completed,
    Reopened,
    /// A repeating task moved on to its next occurrence instead of closing.
    Advanced {
        next_due: Option<Local>,
    },
}

impl Completion {
    /// `completed`, `reopened` or `advanced`, as the API reports it.
    pub fn name(&self) -> &'static str {
        match self {
            Completion::Completed => "completed",
            Completion::Reopened => "reopened",
            Completion::Advanced { .. } => "advanced",
        }
    }

    /// The new due date of a task that moved on to its next occurrence.
    pub fn next_due(&self) -> Option<Local> {
        match self {
            Completion::Advanced { next_due } => *next_due,
            _ => None,
        }
    }
}

pub fn new_todo(
    uid: &str,
    fields: &TodoFields,
    tz: Tz,
    now: DateTime<Utc>,
) -> Result<Component, EditError> {
    let due = fields.validate()?;
    if fields.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return invalid("a task needs a title");
    }
    let mut cal = new_calendar(PRODID);

    let mut todo = Component::new("VTODO");
    todo.properties.push(Property::new("UID", uid));
    todo.properties.push(Property::new("CREATED", format_utc(now)));
    todo.properties
        .push(Property::new("STATUS", "NEEDS-ACTION"));
    touch(&mut todo, now);
    apply(&mut todo, fields, due, tz)?;
    let timed = todo_has_tzid(&todo, tz);
    cal.components.push(todo);
    if timed {
        ensure_vtimezone(&mut cal, tz);
    }
    Ok(cal)
}

pub fn edit_todo(
    cal: &mut Component,
    fields: &TodoFields,
    tz: Tz,
    now: DateTime<Utc>,
) -> Result<(), EditError> {
    let due = fields.validate()?;
    if fields.title.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return invalid("a task needs a title");
    }
    let todo = master(cal)?;
    apply(todo, fields, due, tz)?;
    touch(todo, now);
    if todo_has_tzid(todo, tz) {
        ensure_vtimezone(cal, tz);
    }
    Ok(())
}

/// Mark a task done or not done. Completing a repeating task moves its dates
/// to the next occurrence and leaves it open, as most task apps do.
pub fn set_completed(
    cal: &mut Component,
    done: bool,
    tz: Tz,
    now: DateTime<Utc>,
) -> Result<Completion, EditError> {
    let resolver = TzResolver::new(tz, cal);
    let todo = master(cal)?;

    let result = if !done {
        reopen(todo);
        Completion::Reopened
    } else if todo.prop("RRULE").is_some() {
        match advance(todo, &resolver)? {
            Some(next_due) => Completion::Advanced {
                next_due: next_due.map(|w| Local::from_when(w, tz)),
            },
            None => {
                complete(todo, now);
                Completion::Completed
            }
        }
    } else {
        complete(todo, now);
        Completion::Completed
    };
    touch(todo, now);
    Ok(result)
}

fn master(cal: &mut Component) -> Result<&mut Component, EditError> {
    match cal.master_mut("VTODO") {
        Some(t) => Ok(t),
        None => invalid("this calendar object has no editable task"),
    }
}

fn apply(
    todo: &mut Component,
    fields: &TodoFields,
    due: Option<Option<Local>>,
    tz: Tz,
) -> Result<(), EditError> {
    apply_basics(todo, fields, due, tz);

    if let Some(rule) = &fields.repeat {
        let rule = rule.trim();
        let rule = rule
            .strip_prefix("RRULE:")
            .unwrap_or(rule)
            .to_ascii_uppercase();
        if rule.is_empty() {
            todo.remove("RRULE");
        } else {
            check_rule(&rule)?;
            todo.set(Property::new("RRULE", rule));
        }
    }

    if let Some(tags) = &fields.categories {
        let tags = clean_tags(tags)?;
        todo.remove("CATEGORIES");
        if !tags.is_empty() {
            let value = tags.iter().map(|t| escape_text(t)).collect::<Vec<_>>().join(",");
            todo.properties.push(Property::new("CATEGORIES", value));
        }
    }

    if let Some(parent) = &fields.parent {
        let parent = parent.trim();
        // Written as is into RELATED-TO, so it must stay on one line.
        if parent.len() > MAX_UID || parent.chars().any(char::is_control) {
            return invalid("that isn't a valid parent task");
        }
        if todo.text("UID").as_deref() == Some(parent) {
            return invalid("a task can't be its own subtask");
        }
        todo.properties
            .retain(|p| !(p.name.eq_ignore_ascii_case("RELATED-TO") && is_parent_link(p)));
        if !parent.is_empty() {
            todo.properties
                .push(Property::new("RELATED-TO", parent).with_param("RELTYPE", "PARENT"));
        }
    }

    if let Some(minutes) = &fields.reminders {
        if minutes.len() > MAX_REMINDERS {
            return invalid(format!("a task can have at most {MAX_REMINDERS} reminders"));
        }
        if minutes.iter().any(|m| m.abs() > MAX_REMINDER_OFFSET) {
            return invalid("a reminder can be at most four weeks from the due date");
        }
        let mut minutes = minutes.clone();
        minutes.sort_unstable_by(|a, b| b.cmp(a));
        minutes.dedup();
        // Replace only the alarms read back as reminders (see `reminders` in read.rs): alarms
        // at a fixed time, and alarms relative to a start the task has, are another client's.
        let has_start = todo.prop("DTSTART").is_some();
        todo.components.retain(|c| {
            !(c.name.eq_ignore_ascii_case("VALARM")
                && relative_trigger(c).is_some_and(|(_, end)| end || !has_start))
        });
        let title = todo.text("SUMMARY").unwrap_or_default();
        for m in minutes {
            todo.components.push(alarm(m, &title));
        }
    }

    // Setting a repeat needs dates to repeat, and setting reminders a due time to
    // count back from. (Other clients' existing rules and alarms are left alone.)
    let dated = todo.prop("DUE").is_some() || todo.prop("DTSTART").is_some();
    if fields.repeat.as_deref().is_some_and(|r| !r.trim().is_empty()) && !dated {
        return invalid("a repeating task needs a due date");
    }
    if fields.reminders.as_ref().is_some_and(|r| !r.is_empty()) && todo.prop("DUE").is_none() {
        return invalid("reminders need a due date");
    }
    Ok(())
}

fn check_rule(rule: &str) -> Result<(), EditError> {
    if rule.len() > 300 {
        return invalid("the repeat rule is too long");
    }
    rule.parse::<rrule::RRule<rrule::Unvalidated>>()
        .map(|_| ())
        .map_err(|e| EditError(format!("the repeat rule {rule:?} isn't valid: {e}")))
}

/// Trimmed, de-duplicated (ignoring case) and checked tags.
fn clean_tags(tags: &[String]) -> Result<Vec<String>, EditError> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = t.trim().trim_start_matches('#').trim();
        if t.is_empty() || out.iter().any(|o| o.eq_ignore_ascii_case(t)) {
            continue;
        }
        if t.chars().count() > MAX_TAG_LEN {
            return invalid(format!("a tag can be at most {MAX_TAG_LEN} characters"));
        }
        out.push(t.to_owned());
    }
    if out.len() > MAX_TAGS {
        return invalid(format!("a task can have at most {MAX_TAGS} tags"));
    }
    Ok(out)
}

/// A display alarm `minutes` before the task's due time.
fn alarm(minutes: i32, title: &str) -> Component {
    let mut a = Component::new("VALARM");
    a.properties.push(Property::new("ACTION", "DISPLAY"));
    a.properties.push(Property::new(
        "DESCRIPTION",
        escape_text(if title.is_empty() { "Task due" } else { title }),
    ));
    a.properties
        .push(Property::new("TRIGGER", format_offset(minutes)).with_param("RELATED", "END"));
    a
}

/// `-PT15M` for 15 minutes before, `PT9H`-style values for after, `-P1D` for whole days.
fn format_offset(minutes_before: i32) -> String {
    if minutes_before == 0 {
        return "PT0S".into();
    }
    let sign = if minutes_before > 0 { "-" } else { "" };
    let m = minutes_before.unsigned_abs();
    if m % (24 * 60) == 0 {
        format!("{sign}P{}D", m / (24 * 60))
    } else {
        format!("{sign}PT{m}M")
    }
}

fn apply_basics(todo: &mut Component, fields: &TodoFields, due: Option<Option<Local>>, tz: Tz) {
    if let Some(t) = &fields.title {
        todo.set_text("SUMMARY", t.trim());
    }
    if let Some(d) = &fields.description {
        todo.set_text("DESCRIPTION", d.trim_end());
    }
    match fields.priority {
        Some(0) => todo.remove("PRIORITY"),
        Some(p) => todo.set(Property::new("PRIORITY", p.to_string())),
        None => {}
    }
    match due {
        None => {}
        Some(None) => todo.remove("DUE"),
        Some(Some(l)) => {
            // DUE and DURATION are mutually exclusive, and DTSTART may not be after DUE.
            todo.remove("DURATION");
            let resolver = TzResolver::new(tz, &Component::new("VCALENDAR"));
            let new_due = l.instant(tz);
            let start_after_due = todo
                .prop("DTSTART")
                .and_then(|p| parse_when(p, &resolver))
                .is_some_and(|s| s.instant(tz) > new_due);
            if start_after_due {
                todo.remove("DTSTART");
            }
            todo.set(l.to_property("DUE", tz));
        }
    }
}

fn complete(todo: &mut Component, now: DateTime<Utc>) {
    todo.set(Property::new("STATUS", "COMPLETED"));
    todo.set(Property::new("COMPLETED", format_utc(now)));
    todo.set(Property::new("PERCENT-COMPLETE", "100"));
}

fn reopen(todo: &mut Component) {
    todo.set(Property::new("STATUS", "NEEDS-ACTION"));
    todo.remove("COMPLETED");
    todo.remove("PERCENT-COMPLETE");
}

/// Move DTSTART/DUE to the next occurrence. `Ok(None)` when the series is over;
/// `Ok(Some(new_due))` otherwise.
fn advance(todo: &mut Component, tz: &TzResolver) -> Result<Option<Option<When>>, EditError> {
    let start = todo.prop("DTSTART").and_then(|p| parse_when(p, tz));
    let due = todo.prop("DUE").and_then(|p| parse_when(p, tz));
    // RFC 5545 anchors a VTODO's recurrence on DTSTART; many clients only set DUE.
    let Some(anchor) = start.or(due) else {
        return Ok(None);
    };
    let next = recurrence::next_after(todo, anchor, tz).map_err(EditError)?;
    let Some(next) = next else { return Ok(None) };

    let mut new_due = None;
    for (name, old) in [("DTSTART", start), ("DUE", due)] {
        let Some(old) = old else { continue };
        let moved = shift(old, anchor, next);
        let prop = todo.prop(name).expect("parsed above").clone();
        todo.set(rewrite_like(&prop, moved));
        if name == "DUE" {
            new_due = Some(moved);
        }
    }
    // Keep a COUNT-limited series finishing where it would have.
    if let Some(rule) = todo.prop("RRULE").cloned() {
        todo.set(Property {
            value: decrement_count(&rule.value),
            ..rule
        });
    }
    reopen(todo);
    Ok(Some(new_due))
}

/// `value` moved by the same amount the anchor moved from `from` to `to`.
fn shift(value: When, from: When, to: When) -> When {
    let days = date_of(to) - date_of(from);
    match (value, from, to) {
        (When::DateTime(v), When::DateTime(f), When::DateTime(t)) => {
            // Keep wall-clock time across DST: shift the local time, not the instant.
            let local = v.naive_local() + (t.naive_local() - f.naive_local());
            When::DateTime(localize(v.timezone(), local))
        }
        (When::Date(v), ..) => When::Date(v + days),
        (When::DateTime(v), ..) => When::DateTime(localize(v.timezone(), v.naive_local() + days)),
    }
}

/// A property with a new value in the same form as `like` (UTC, TZID or floating).
fn rewrite_like(like: &Property, when: When) -> Property {
    let mut p = like.clone();
    p.value = match when {
        When::Date(d) => d.format("%Y%m%d").to_string(),
        When::DateTime(dt) if like.value.ends_with(['Z', 'z']) => format_utc(dt),
        When::DateTime(dt) => dt.naive_local().format("%Y%m%dT%H%M%S").to_string(),
    };
    p
}

fn decrement_count(rule: &str) -> String {
    rule.split(';')
        .map(|part| {
            match part
                .to_ascii_uppercase()
                .strip_prefix("COUNT=")
                .and_then(|n| n.parse::<u32>().ok())
            {
                Some(n) => format!("COUNT={}", n.saturating_sub(1).max(1)),
                None => part.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn todo_has_tzid(todo: &Component, tz: Tz) -> bool {
    todo.properties
        .iter()
        .any(|p| p.param("TZID") == Some(tz.name()))
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use chrono_tz::Pacific::Auckland;

    use super::*;
    use crate::{ical::parse_calendar, model::ObjectRef, todos::todos};

    #[test]
    fn completion_names() {
        assert_eq!(Completion::Completed.name(), "completed");
        assert_eq!(Completion::Reopened.next_due(), None);
        let next = Local::parse("2026-12-05");
        let adv = Completion::Advanced { next_due: next };
        assert_eq!((adv.name(), adv.next_due()), ("advanced", next));
    }

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap()
    }

    fn fields(title: &str, due: Option<&str>, priority: Option<u8>) -> TodoFields {
        TodoFields {
            title: Some(title.into()),
            due: due.map(Into::into),
            priority,
            ..Default::default()
        }
    }

    fn read(cal: &Component) -> serde_json::Value {
        let cal = parse_calendar(&cal.to_ics()).unwrap();
        let list = todos(
            &cal,
            ObjectRef {
                calendar: "t",
                resource: "r.ics",
                etag: None,
            },
            Auckland,
        );
        serde_json::to_value(&list[0]).unwrap()
    }

    #[test]
    fn repeat_tags_parent_and_reminders_round_trip() {
        let f = TodoFields {
            repeat: Some("freq=weekly;byday=mo,th".into()),
            categories: Some(vec!["Bills".into(), " #home ".into(), "bills".into(), "".into()]),
            parent: Some("parent-uid".into()),
            reminders: Some(vec![15, 1440, 15, -540]),
            ..fields("Pay rent", Some("2026-12-07T17:00"), None)
        };
        let cal = new_todo("u1", &f, Auckland, now()).unwrap();
        let ics = cal.to_ics();
        assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=MO,TH"), "{ics}");
        assert!(ics.contains("CATEGORIES:Bills,home"), "{ics}");
        assert!(ics.contains("RELATED-TO;RELTYPE=PARENT:parent-uid"), "{ics}");
        assert!(ics.contains("TRIGGER;RELATED=END:-P1D"), "{ics}");
        assert!(ics.contains("TRIGGER;RELATED=END:-PT15M"), "{ics}");
        assert!(ics.contains("TRIGGER;RELATED=END:PT540M"), "{ics}");

        let v = read(&cal);
        assert_eq!(v["repeat"], "FREQ=WEEKLY;BYDAY=MO,TH");
        assert_eq!(v["categories"], serde_json::json!(["Bills", "home"]));
        assert_eq!(v["parent"], "parent-uid");
        assert_eq!(v["reminders"], serde_json::json!([1440, 15, -540]));
        assert_eq!(v["recurring"], true);
    }

    #[test]
    fn editing_reminders_keeps_fixed_time_alarms_and_clearing_works() {
        let mut c = parse_calendar(
            "BEGIN:VCALENDAR\nBEGIN:VTODO\nUID:t\nSUMMARY:x\nDUE;VALUE=DATE:20261203\nRRULE:FREQ=MONTHLY\nRELATED-TO;RELTYPE=SIBLING:s\nRELATED-TO:p\nCATEGORIES:a\nBEGIN:VALARM\nTRIGGER:-PT1H\nACTION:DISPLAY\nEND:VALARM\nBEGIN:VALARM\nTRIGGER;VALUE=DATE-TIME:20261202T200000Z\nACTION:DISPLAY\nEND:VALARM\nEND:VTODO\nEND:VCALENDAR\n",
        )
        .unwrap();
        assert_eq!(read(&c)["reminders"], serde_json::json!([60]));
        assert_eq!(read(&c)["parent"], "p");
        let f = TodoFields {
            repeat: Some(String::new()),
            categories: Some(vec![]),
            parent: Some(String::new()),
            reminders: Some(vec![0]),
            ..Default::default()
        };
        edit_todo(&mut c, &f, Auckland, now()).unwrap();
        let ics = c.to_ics();
        assert!(!ics.contains("RRULE") && !ics.contains("CATEGORIES"), "{ics}");
        assert!(ics.contains("RELTYPE=SIBLING:s") && !ics.contains("RELATED-TO:p"), "{ics}");
        assert!(ics.contains("VALUE=DATE-TIME:20261202T200000Z"), "{ics}");
        assert!(!ics.contains("-PT1H") && ics.contains("TRIGGER;RELATED=END:PT0S"), "{ics}");
    }

    #[test]
    fn repeat_and_reminders_need_a_due_date() {
        let rep = TodoFields {
            repeat: Some("FREQ=DAILY".into()),
            ..fields("x", None, None)
        };
        assert!(new_todo("u", &rep, Auckland, now()).is_err());
        let rem = TodoFields {
            reminders: Some(vec![10]),
            ..fields("x", None, None)
        };
        assert!(new_todo("u", &rem, Auckland, now()).is_err());
        let bad = TodoFields {
            repeat: Some("FREQ=SOMETIMES".into()),
            ..fields("x", Some("2026-12-03"), None)
        };
        assert!(new_todo("u", &bad, Auckland, now()).is_err());

        let mut c = new_todo("u", &fields("x", None, None), Auckland, now()).unwrap();
        let own = TodoFields { parent: Some("u".into()), ..Default::default() };
        assert!(edit_todo(&mut c, &own, Auckland, now()).is_err());
    }

    #[test]
    fn durations() {
        use crate::todos::read::parse_duration;
        assert_eq!(parse_duration("-PT15M"), Some(-900));
        assert_eq!(parse_duration("P1DT2H"), Some(93_600));
        assert_eq!(parse_duration("-P1W"), Some(-604_800));
        assert_eq!(parse_duration("PT0S"), Some(0));
        assert_eq!(parse_duration("P"), None);
        assert_eq!(parse_duration("PT5"), None);
        assert_eq!(parse_duration("1H"), None);
    }

    #[test]
    fn creates_tasks() {
        let c = new_todo(
            "u1",
            &fields("Pay rent", Some("2026-12-03"), Some(1)),
            Auckland,
            now(),
        )
        .unwrap();
        let j = read(&c);
        assert_eq!(
            (
                j["title"].as_str(),
                j["due"].as_str(),
                j["priority"].as_u64()
            ),
            (Some("Pay rent"), Some("2026-12-03"), Some(1))
        );
        assert_eq!(j["status"], "NEEDS-ACTION");
        assert!(
            !c.to_ics().contains("VTIMEZONE"),
            "date-only due needs no zone"
        );

        let c = new_todo(
            "u2",
            &fields("Call", Some("2026-12-03T15:00"), None),
            Auckland,
            now(),
        )
        .unwrap();
        assert!(
            c.to_ics()
                .contains("DUE;TZID=Pacific/Auckland:20261203T150000")
        );
        assert!(c.to_ics().contains("BEGIN:VTIMEZONE"));
        assert_eq!(read(&c)["due"], "2026-12-03T15:00:00");

        assert!(new_todo("u3", &fields("  ", None, None), Auckland, now()).is_err());
        assert!(new_todo("u4", &fields("x", Some("someday"), None), Auckland, now()).is_err());
        assert!(new_todo("u5", &fields("x", None, Some(12)), Auckland, now()).is_err());
    }

    #[test]
    fn edits_and_clears_fields_keeping_unknown_properties() {
        let mut c = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VTODO\nUID:t\nSUMMARY:Old\nDUE;VALUE=DATE:20261203\nPRIORITY:5\nX-TASKS-ORG-ORDER:7\nBEGIN:VALARM\nTRIGGER:-PT1H\nACTION:DISPLAY\nEND:VALARM\nEND:VTODO\nEND:VCALENDAR\n").unwrap();
        let f = TodoFields {
            title: Some("New".into()),
            due: Some(String::new()),
            priority: Some(0),
            description: Some("notes".into()),
            ..Default::default()
        };
        edit_todo(&mut c, &f, Auckland, now()).unwrap();
        let ics = c.to_ics();
        assert!(ics.contains("X-TASKS-ORG-ORDER:7") && ics.contains("TRIGGER:-PT1H"));
        let j = read(&c);
        assert_eq!(j["title"], "New");
        assert_eq!(j["due"], serde_json::Value::Null);
        assert_eq!(j["priority"], serde_json::Value::Null);
        assert_eq!(j["description"], "notes");
    }

    #[test]
    fn complete_and_reopen() {
        let mut c = new_todo("u", &fields("x", None, None), Auckland, now()).unwrap();
        assert_eq!(
            set_completed(&mut c, true, Auckland, now()).unwrap(),
            Completion::Completed
        );
        let j = read(&c);
        assert_eq!(j["status"], "COMPLETED");
        assert_eq!(j["percent"], 100);
        assert_eq!(j["completed"], "2026-12-01T13:00:00");

        assert_eq!(
            set_completed(&mut c, false, Auckland, now()).unwrap(),
            Completion::Reopened
        );
        let j = read(&c);
        assert_eq!(j["status"], "NEEDS-ACTION");
        assert_eq!(j["completed"], serde_json::Value::Null);
    }

    #[test]
    fn completing_a_repeating_task_advances_it() {
        let mut c = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VTODO\nUID:p\nSUMMARY:Water plants\nDUE;VALUE=DATE:20261202\nRRULE:FREQ=WEEKLY;BYDAY=WE,SA\nEND:VTODO\nEND:VCALENDAR\n").unwrap();
        let r = set_completed(&mut c, true, Auckland, now()).unwrap();
        assert_eq!(
            r,
            Completion::Advanced {
                next_due: Some(Local::parse("2026-12-05").unwrap())
            }
        );
        let j = read(&c);
        assert_eq!(j["status"], "NEEDS-ACTION");
        assert_eq!(j["due"], "2026-12-05");
        set_completed(&mut c, true, Auckland, now()).unwrap();
        assert_eq!(read(&c)["due"], "2026-12-09");
    }

    #[test]
    fn repeating_task_with_start_and_timed_due_keeps_wall_clock_time() {
        // Weekly 9:00–10:00 across the end of NZ daylight saving (5 April 2026).
        let mut c = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VTODO\nUID:w\nSUMMARY:Report\nDTSTART;TZID=Pacific/Auckland:20260401T090000\nDUE;TZID=Pacific/Auckland:20260401T100000\nRRULE:FREQ=WEEKLY\nEND:VTODO\nEND:VCALENDAR\n").unwrap();
        set_completed(&mut c, true, Auckland, now()).unwrap();
        let ics = c.to_ics();
        assert!(
            ics.contains("DTSTART;TZID=Pacific/Auckland:20260408T090000"),
            "{ics}"
        );
        assert!(ics.contains("DUE;TZID=Pacific/Auckland:20260408T100000"));
    }

    #[test]
    fn finished_series_completes_and_count_counts_down() {
        let mut c = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VTODO\nUID:c\nSUMMARY:x\nDUE;VALUE=DATE:20261201\nRRULE:FREQ=DAILY;COUNT=2\nEND:VTODO\nEND:VCALENDAR\n").unwrap();
        assert!(matches!(
            set_completed(&mut c, true, Auckland, now()).unwrap(),
            Completion::Advanced { .. }
        ));
        assert!(c.to_ics().contains("RRULE:FREQ=DAILY;COUNT=1"));
        assert_eq!(
            set_completed(&mut c, true, Auckland, now()).unwrap(),
            Completion::Completed
        );
        assert_eq!(read(&c)["status"], "COMPLETED");
    }

    #[test]
    fn moving_due_before_start_drops_the_start() {
        let mut c = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VTODO\nUID:s\nSUMMARY:x\nDTSTART;VALUE=DATE:20261210\nDUE;VALUE=DATE:20261212\nEND:VTODO\nEND:VCALENDAR\n").unwrap();
        edit_todo(
            &mut c,
            &TodoFields {
                due: Some("2026-12-05".into()),
                ..Default::default()
            },
            Auckland,
            now(),
        )
        .unwrap();
        assert!(!c.to_ics().contains("DTSTART"));
    }
}
