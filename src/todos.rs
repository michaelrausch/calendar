//! VTODO resources → tasks for the API.

use std::cmp::Ordering;

use chrono_tz::Tz;
use serde::Serialize;

use crate::{
    ical::{
        Component,
        time::{TzResolver, parse_when},
        unescape_text,
    },
    model::{Local, ObjectRef},
    recurrence,
};

#[derive(Debug, Clone, Serialize)]
pub struct Todo {
    /// `calendar/resource`
    pub id: String,
    pub calendar: String,
    pub resource: String,
    pub uid: String,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start: Option<Local>,
    pub due: Option<Local>,
    /// 1 (highest) … 9 (lowest); `None` when unset.
    pub priority: Option<u8>,
    /// NEEDS-ACTION, IN-PROCESS, COMPLETED or CANCELLED.
    pub status: String,
    pub percent: Option<u8>,
    pub completed: Option<Local>,
    pub categories: Vec<String>,
    pub recurring: bool,
    pub etag: Option<String>,
}

impl Todo {
    pub fn is_open(&self) -> bool {
        !matches!(self.status.as_str(), "COMPLETED" | "CANCELLED")
    }
}

/// The VTODOs in one calendar object. Overridden instances of recurring
/// tasks are not listed separately; the master stands for the series.
pub fn todos(cal: &Component, obj: ObjectRef, display: Tz) -> Vec<Todo> {
    let tz = TzResolver::new(display, cal);
    cal.children("VTODO")
        .filter(|t| t.prop("RECURRENCE-ID").is_none())
        .map(|t| {
            let when = |name: &str| {
                t.prop(name)
                    .and_then(|p| parse_when(p, &tz))
                    .map(|w| Local::from_when(w, display))
            };
            let completed = when("COMPLETED");
            let status = t
                .text("STATUS")
                .map(|s| s.to_ascii_uppercase())
                // Some clients only set COMPLETED.
                .unwrap_or_else(|| {
                    if completed.is_some() {
                        "COMPLETED"
                    } else {
                        "NEEDS-ACTION"
                    }
                    .to_owned()
                });
            Todo {
                id: format!("{}/{}", obj.calendar, obj.resource),
                calendar: obj.calendar.to_owned(),
                resource: obj.resource.to_owned(),
                uid: t.text("UID").unwrap_or_default(),
                title: t.text("SUMMARY").unwrap_or_default(),
                description: t.text("DESCRIPTION"),
                location: t.text("LOCATION"),
                start: when("DTSTART"),
                due: when("DUE"),
                priority: t
                    .prop("PRIORITY")
                    .and_then(|p| p.value.trim().parse::<u8>().ok())
                    .filter(|p| (1..=9).contains(p)),
                status,
                percent: t
                    .prop("PERCENT-COMPLETE")
                    .and_then(|p| p.value.trim().parse::<u8>().ok())
                    .map(|p| p.min(100)),
                completed,
                categories: t
                    .props("CATEGORIES")
                    .flat_map(|p| split_list(&p.value))
                    .collect(),
                recurring: recurrence::is_recurring(t),
                etag: obj.etag.map(str::to_owned),
            }
        })
        .collect()
}

/// Order for the task list: by due date (undated last), then priority, then title.
pub fn compare(a: &Todo, b: &Todo, display: Tz) -> Ordering {
    let due = |t: &Todo| t.due.map(|d| d.instant(display));
    let by_due = match (due(a), due(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    };
    by_due
        .then_with(|| a.priority.unwrap_or(10).cmp(&b.priority.unwrap_or(10)))
        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
}

/// Split a comma-separated TEXT list, honouring `\,` escapes.
fn split_list(value: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    let mut escaped = false;
    for c in value.chars() {
        match (c, escaped) {
            (',', false) => items.push(std::mem::take(&mut current)),
            ('\\', false) => {
                escaped = true;
                current.push(c);
                continue;
            }
            _ => current.push(c),
        }
        escaped = false;
    }
    items.push(current);
    items
        .iter()
        .map(|s| unescape_text(s.trim()))
        .filter(|s| !s.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono_tz::Pacific::Auckland;

    use super::*;
    use crate::ical::parse_calendar;

    const OBJ: ObjectRef = ObjectRef {
        calendar: "tasks",
        resource: "t1.ics",
        etag: None,
    };

    fn parse(vtodos: &str) -> Vec<Todo> {
        let cal = parse_calendar(&format!("BEGIN:VCALENDAR\n{vtodos}END:VCALENDAR\n")).unwrap();
        todos(&cal, OBJ, Auckland)
    }

    #[test]
    fn maps_fields() {
        let t = &parse(
            "BEGIN:VTODO\nUID:t\nSUMMARY:Pay rent\nDUE;VALUE=DATE:20261205\nPRIORITY:1\nPERCENT-COMPLETE:40\nSTATUS:IN-PROCESS\nCATEGORIES:home,money\\, bills\nEND:VTODO\n",
        )[0];
        let j = serde_json::to_value(t).unwrap();
        assert_eq!(j["title"], "Pay rent");
        assert_eq!(j["due"], "2026-12-05");
        assert_eq!(j["priority"], 1);
        assert_eq!(j["percent"], 40);
        assert_eq!(j["status"], "IN-PROCESS");
        assert_eq!(j["categories"], serde_json::json!(["home", "money, bills"]));
        assert_eq!(j["id"], "tasks/t1.ics");
        assert!(t.is_open());
    }

    #[test]
    fn completed_inferred_and_priority_zero_is_unset() {
        let t = &parse(
            "BEGIN:VTODO\nUID:t\nSUMMARY:x\nPRIORITY:0\nCOMPLETED:20261201T000000Z\nEND:VTODO\n",
        )[0];
        assert_eq!(t.status, "COMPLETED");
        assert_eq!(t.priority, None);
        assert!(!t.is_open());
        assert_eq!(
            serde_json::to_value(t.completed).unwrap(),
            "2026-12-01T13:00:00"
        );
    }

    #[test]
    fn ordering() {
        let mut ts = parse(
            "BEGIN:VTODO\nUID:a\nSUMMARY:undated\nEND:VTODO\n\
             BEGIN:VTODO\nUID:b\nSUMMARY:later\nDUE:20261210T000000Z\nEND:VTODO\n\
             BEGIN:VTODO\nUID:c\nSUMMARY:soon low\nDUE;VALUE=DATE:20261202\nPRIORITY:9\nEND:VTODO\n\
             BEGIN:VTODO\nUID:d\nSUMMARY:soon high\nDUE;VALUE=DATE:20261202\nPRIORITY:1\nEND:VTODO\n",
        );
        ts.sort_by(|a, b| compare(a, b, Auckland));
        let titles: Vec<_> = ts.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["soon high", "soon low", "later", "undated"]);
    }
}
