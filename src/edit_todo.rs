//! Creating, editing and completing VTODOs.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::Deserialize;

use crate::{
    edit::{EditError, PRODID, ensure_vtimezone, invalid, touch, utc},
    ical::{
        Component, Property,
        time::{TzResolver, When, parse_when},
    },
    model::Local,
    recurrence,
};

const MAX_TITLE: usize = 1_000;
const MAX_DESCRIPTION: usize = 50_000;

/// Task fields. `None` leaves a field alone; for `due` and `description` an
/// empty string clears it, and `priority: 0` clears the priority.
#[derive(Debug, Default, Clone, Deserialize)]
pub struct TodoFields {
    pub title: Option<String>,
    pub description: Option<String>,
    /// `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM` in the configured zone.
    pub due: Option<String>,
    /// 1 (highest) … 9 (lowest).
    pub priority: Option<u8>,
}

impl TodoFields {
    fn validate(&self) -> Result<Option<Option<Local>>, EditError> {
        if self
            .title
            .as_ref()
            .is_some_and(|t| t.chars().count() > MAX_TITLE)
        {
            return invalid(format!("title is too long (max {MAX_TITLE} characters)"));
        }
        if self
            .description
            .as_ref()
            .is_some_and(|t| t.chars().count() > MAX_DESCRIPTION)
        {
            return invalid(format!(
                "notes are too long (max {MAX_DESCRIPTION} characters)"
            ));
        }
        if self.priority.is_some_and(|p| p > 9) {
            return invalid("priority must be between 0 (none) and 9");
        }
        match self.due.as_deref() {
            None => Ok(None),
            Some("") => Ok(Some(None)),
            Some(v) => Local::parse(v)
                .map(|l| Some(Some(l)))
                .ok_or_else(|| EditError(format!("{v:?} is not YYYY-MM-DD or YYYY-MM-DDTHH:MM"))),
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
    let mut cal = Component::new("VCALENDAR");
    cal.properties.push(Property::new("VERSION", "2.0"));
    cal.properties.push(Property::new("PRODID", PRODID));

    let mut todo = Component::new("VTODO");
    todo.properties.push(Property::new("UID", uid));
    todo.properties.push(Property::new("CREATED", utc(now)));
    todo.properties
        .push(Property::new("STATUS", "NEEDS-ACTION"));
    touch(&mut todo, now);
    apply(&mut todo, fields, due, tz);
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
    apply(todo, fields, due, tz);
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
    match cal
        .children_mut("VTODO")
        .find(|t| t.prop("RECURRENCE-ID").is_none())
    {
        Some(t) => Ok(t),
        None => invalid("this calendar object has no editable task"),
    }
}

fn apply(todo: &mut Component, fields: &TodoFields, due: Option<Option<Local>>, tz: Tz) {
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
                .is_some_and(|s| recurrence::instant(s, tz) > new_due);
            if start_after_due {
                todo.remove("DTSTART");
            }
            todo.set(local_prop("DUE", l, tz));
        }
    }
}

fn complete(todo: &mut Component, now: DateTime<Utc>) {
    todo.set(Property::new("STATUS", "COMPLETED"));
    todo.set(Property::new("COMPLETED", utc(now)));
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
    let days = |a: When, b: When| {
        let d = |w: When| match w {
            When::Date(d) => d,
            When::DateTime(dt) => dt.date_naive(),
        };
        d(b) - d(a)
    };
    match (value, from, to) {
        (When::DateTime(v), When::DateTime(f), When::DateTime(t)) => {
            // Keep wall-clock time across DST: shift the local time, not the instant.
            let local = v.naive_local() + (t.naive_local() - f.naive_local());
            When::DateTime(crate::ical::time::localize(v.timezone(), local))
        }
        (When::Date(v), ..) => When::Date(v + days(from, to)),
        (When::DateTime(v), ..) => When::DateTime(crate::ical::time::localize(
            v.timezone(),
            v.naive_local() + days(from, to),
        )),
    }
}

/// A property with a new value in the same form as `like` (UTC, TZID or floating).
fn rewrite_like(like: &Property, when: When) -> Property {
    let mut p = like.clone();
    p.value = match when {
        When::Date(d) => d.format("%Y%m%d").to_string(),
        When::DateTime(dt) if like.value.ends_with(['Z', 'z']) => dt
            .with_timezone(&chrono_tz::UTC)
            .format("%Y%m%dT%H%M%SZ")
            .to_string(),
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

fn local_prop(name: &str, v: Local, tz: Tz) -> Property {
    match v {
        Local::Date(d) => {
            Property::new(name, d.format("%Y%m%d").to_string()).with_param("VALUE", "DATE")
        }
        Local::DateTime(dt) => Property::new(name, dt.format("%Y%m%dT%H%M%S").to_string())
            .with_param("TZID", tz.name()),
    }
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

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap()
    }

    fn fields(title: &str, due: Option<&str>, priority: Option<u8>) -> TodoFields {
        TodoFields {
            title: Some(title.into()),
            due: due.map(Into::into),
            priority,
            description: None,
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
