//! Creating and editing VEVENTs.
//!
//! Edits change the parsed object in place: only the properties the user
//! touched are rewritten, so alarms, attendees and other clients' extensions
//! survive a round-trip through this app.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::Deserialize;

use crate::{
    ical::{Component, Property, vtimezone::vtimezone},
    model::Local,
};

const MAX_TITLE: usize = 1_000;
const MAX_LOCATION: usize = 2_000;
const MAX_DESCRIPTION: usize = 50_000;
pub(crate) const PRODID: &str = "-//calendar-webui//EN";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct EditError(pub String);

pub(crate) fn invalid<T>(msg: impl Into<String>) -> Result<T, EditError> {
    Err(EditError(msg.into()))
}

/// Text fields of an event. `None` leaves a field alone; an empty string clears it.
#[derive(Debug, Default, Clone, Deserialize)]
pub struct EventFields {
    pub title: Option<String>,
    pub location: Option<String>,
    pub description: Option<String>,
}

impl EventFields {
    fn validate(&self) -> Result<(), EditError> {
        let check = |v: &Option<String>, max: usize, what: &str| match v {
            Some(s) if s.chars().count() > max => {
                invalid(format!("{what} is too long (max {max} characters)"))
            }
            _ => Ok(()),
        };
        check(&self.title, MAX_TITLE, "title")?;
        check(&self.location, MAX_LOCATION, "location")?;
        check(&self.description, MAX_DESCRIPTION, "description")
    }
}

/// When an event happens: both dates (all-day, end exclusive) or both date-times
/// in the configured zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Times {
    pub start: Local,
    pub end: Local,
}

impl Times {
    pub fn new(start: Local, end: Local) -> Result<Self, EditError> {
        match (start, end) {
            (Local::Date(s), Local::Date(e)) if e > s => Ok(Self { start, end }),
            (Local::Date(_), Local::Date(_)) => {
                invalid("an all-day event must end after the day it starts")
            }
            (Local::DateTime(s), Local::DateTime(e)) if e >= s => Ok(Self { start, end }),
            (Local::DateTime(_), Local::DateTime(_)) => {
                invalid("the end can't be before the start")
            }
            _ => invalid("start and end must both be dates (all-day) or both be date-times"),
        }
    }

    /// Parse the API's strings; both or neither must be given.
    pub fn parse_pair(start: Option<&str>, end: Option<&str>) -> Result<Option<Self>, EditError> {
        match (start, end) {
            (None, None) => Ok(None),
            (Some(s), Some(e)) => {
                let p = |v: &str| {
                    Local::parse(v).ok_or_else(|| {
                        EditError(format!("{v:?} is not YYYY-MM-DD or YYYY-MM-DDTHH:MM"))
                    })
                };
                Self::new(p(s)?, p(e)?).map(Some)
            }
            _ => invalid("give both start and end, or neither"),
        }
    }

    fn is_all_day(&self) -> bool {
        matches!(self.start, Local::Date(_))
    }
}

/// A new calendar object holding one event.
pub fn new_event(
    uid: &str,
    fields: &EventFields,
    times: Times,
    tz: Tz,
    now: DateTime<Utc>,
) -> Result<Component, EditError> {
    fields.validate()?;
    let mut cal = Component::new("VCALENDAR");
    cal.properties.push(Property::new("VERSION", "2.0"));
    cal.properties.push(Property::new("PRODID", PRODID));

    let mut ev = Component::new("VEVENT");
    ev.properties.push(Property::new("UID", uid));
    ev.properties.push(Property::new("CREATED", utc(now)));
    ev.properties.push(Property::new("SEQUENCE", "0"));
    ev.properties.push(Property::new("DTSTART", ""));
    touch(&mut ev, now);
    write_times(&mut ev, times, tz);
    apply_fields(&mut ev, fields);
    cal.components.push(ev);

    if !times.is_all_day() {
        ensure_vtimezone(&mut cal, tz);
    }
    Ok(cal)
}

/// Apply changes to the event in `cal` (its master VEVENT, for a series).
pub fn edit_event(
    cal: &mut Component,
    fields: &EventFields,
    times: Option<Times>,
    tz: Tz,
    now: DateTime<Utc>,
) -> Result<(), EditError> {
    fields.validate()?;
    let Some(ev) = cal
        .children_mut("VEVENT")
        .find(|e| e.prop("RECURRENCE-ID").is_none())
    else {
        return invalid("this calendar object has no editable event");
    };
    if times.is_some() && crate::recurrence::is_recurring(ev) {
        return invalid("changing the time of a repeating event isn't supported yet");
    }

    apply_fields(ev, fields);
    if let Some(times) = times {
        write_times(ev, times, tz);
        // A rescheduled event is a significant change (RFC 5545 §3.8.7.4).
        let seq = ev
            .prop("SEQUENCE")
            .and_then(|p| p.value.trim().parse::<u32>().ok())
            .unwrap_or(0);
        ev.set(Property::new("SEQUENCE", (seq + 1).to_string()));
    }
    touch(ev, now);

    if times.is_some_and(|t| !t.is_all_day()) {
        ensure_vtimezone(cal, tz);
    }
    Ok(())
}

fn apply_fields(ev: &mut Component, fields: &EventFields) {
    for (name, value) in [
        ("SUMMARY", &fields.title),
        ("LOCATION", &fields.location),
        ("DESCRIPTION", &fields.description),
    ] {
        if let Some(v) = value {
            ev.set_text(name, v.trim_end());
        }
    }
}

fn write_times(ev: &mut Component, times: Times, tz: Tz) {
    let prop = |name: &str, v: Local| match v {
        Local::Date(d) => {
            Property::new(name, d.format("%Y%m%d").to_string()).with_param("VALUE", "DATE")
        }
        Local::DateTime(dt) => Property::new(name, dt.format("%Y%m%dT%H%M%S").to_string())
            .with_param("TZID", tz.name()),
    };
    ev.remove("DURATION");
    ev.remove("DTEND");
    ev.set(prop("DTSTART", times.start));
    ev.insert_after("DTSTART", prop("DTEND", times.end));
}

pub(crate) fn touch(ev: &mut Component, now: DateTime<Utc>) {
    ev.set(Property::new("DTSTAMP", utc(now)));
    ev.set(Property::new("LAST-MODIFIED", utc(now)));
}

/// Make sure the object defines the zone we write TZIDs in.
pub(crate) fn ensure_vtimezone(cal: &mut Component, tz: Tz) {
    let present = cal
        .children("VTIMEZONE")
        .any(|v| v.prop("TZID").is_some_and(|p| p.value == tz.name()));
    if !present {
        let at = cal
            .components
            .iter()
            .position(|c| c.name != "VTIMEZONE")
            .unwrap_or(cal.components.len());
        cal.components.insert(at, vtimezone(tz));
    }
}

pub(crate) fn utc(t: DateTime<Utc>) -> String {
    t.format("%Y%m%dT%H%M%SZ").to_string()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use chrono_tz::Pacific::Auckland;

    use super::*;
    use crate::{
        events::occurrences,
        ical::parse_calendar,
        model::{ObjectRef, Range},
    };

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap()
    }

    fn times(s: &str, e: &str) -> Times {
        Times::new(Local::parse(s).unwrap(), Local::parse(e).unwrap()).unwrap()
    }

    fn fields(title: &str) -> EventFields {
        EventFields {
            title: Some(title.into()),
            ..Default::default()
        }
    }

    /// Read an object back through the same path the API uses.
    fn read_back(ics: &str) -> serde_json::Value {
        let cal = parse_calendar(ics).unwrap();
        let r = Range {
            start: Local::parse("2026-01-01").unwrap().instant(Auckland),
            end: Local::parse("2027-01-01").unwrap().instant(Auckland),
        };
        let occ = occurrences(
            &cal,
            ObjectRef {
                calendar: "c",
                resource: "r.ics",
                etag: None,
            },
            Auckland,
            &r,
        );
        assert_eq!(occ.len(), 1);
        serde_json::to_value(&occ[0]).unwrap()
    }

    #[test]
    fn creates_timed_event_with_vtimezone() {
        let cal = new_event(
            "uid-1",
            &EventFields {
                location: Some("Café; Room 1".into()),
                ..fields("Plan, then do")
            },
            times("2026-12-03T09:30", "2026-12-03T10:00"),
            Auckland,
            now(),
        )
        .unwrap();
        let ics = cal.to_ics();
        assert!(ics.contains("DTSTART;TZID=Pacific/Auckland:20261203T093000\r\n"));
        assert!(ics.contains("SUMMARY:Plan\\, then do\r\n"));
        assert!(ics.contains("BEGIN:VTIMEZONE\r\nTZID:Pacific/Auckland"));
        let j = read_back(&ics);
        assert_eq!(j["title"], "Plan, then do");
        assert_eq!(j["location"], "Café; Room 1");
        assert_eq!(j["start"], "2026-12-03T09:30:00");
        assert_eq!(j["end"], "2026-12-03T10:00:00");
        assert_eq!(j["uid"], "uid-1");
    }

    #[test]
    fn creates_all_day_event_without_vtimezone() {
        let ics = new_event(
            "u",
            &fields("Holiday"),
            times("2026-12-19", "2026-12-28"),
            Auckland,
            now(),
        )
        .unwrap()
        .to_ics();
        assert!(ics.contains("DTSTART;VALUE=DATE:20261219\r\nDTEND;VALUE=DATE:20261228\r\n"));
        assert!(!ics.contains("VTIMEZONE"));
        assert_eq!(read_back(&ics)["all_day"], true);
    }

    #[test]
    fn edit_preserves_unknown_properties_and_bumps_sequence() {
        let original = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Apple Inc.//macOS//EN\r\nBEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261201T200000Z\r\nDURATION:PT1H\r\nSUMMARY:Old\r\nSEQUENCE:3\r\nATTENDEE;CN=Jane:mailto:jane@example.com\r\nX-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let mut cal = parse_calendar(original).unwrap();
        edit_event(
            &mut cal,
            &fields("New"),
            Some(times("2026-12-02T10:00", "2026-12-02T11:30")),
            Auckland,
            now(),
        )
        .unwrap();
        let ics = cal.to_ics();
        for keep in [
            "ATTENDEE;CN=Jane:mailto:jane@example.com",
            "X-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC",
            "TRIGGER:-PT15M",
            "PRODID:-//Apple Inc.//macOS//EN",
        ] {
            assert!(ics.contains(keep), "lost {keep}");
        }
        assert!(!ics.contains("DURATION"), "DURATION replaced by DTEND");
        assert!(ics.contains("SEQUENCE:4\r\n"));
        assert!(ics.contains("LAST-MODIFIED:20261201T000000Z"));
        let j = read_back(&ics);
        assert_eq!(j["title"], "New");
        assert_eq!(j["start"], "2026-12-02T10:00:00");
        assert_eq!(j["end"], "2026-12-02T11:30:00");
    }

    #[test]
    fn text_only_edit_keeps_times_and_sequence() {
        let mut cal = new_event(
            "u",
            &fields("A"),
            times("2026-12-03T09:00", "2026-12-03T10:00"),
            Auckland,
            now(),
        )
        .unwrap();
        let fields = EventFields {
            description: Some("notes\nline 2".into()),
            location: Some(String::new()),
            ..Default::default()
        };
        edit_event(&mut cal, &fields, None, Auckland, now()).unwrap();
        let ics = cal.to_ics();
        assert!(ics.contains("SEQUENCE:0\r\n"));
        assert!(ics.contains("DESCRIPTION:notes\\nline 2\r\n"));
        assert_eq!(read_back(&ics)["title"], "A");
        assert_eq!(
            cal.to_ics().matches("BEGIN:VTIMEZONE").count(),
            1,
            "no duplicate VTIMEZONE"
        );
    }

    #[test]
    fn refuses_retiming_a_series() {
        let mut cal = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\nDTSTART:20261201T200000Z\nRRULE:FREQ=DAILY\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        let err = edit_event(
            &mut cal,
            &fields("x"),
            Some(times("2026-12-02T10:00", "2026-12-02T11:00")),
            Auckland,
            now(),
        )
        .unwrap_err();
        assert!(err.0.contains("repeating"));
        // Renaming the series is fine.
        edit_event(&mut cal, &fields("Daily"), None, Auckland, now()).unwrap();
    }

    #[test]
    fn validates_times_and_lengths() {
        assert!(
            Times::parse_pair(Some("2026-12-02"), Some("2026-12-02")).is_err(),
            "all-day needs end > start"
        );
        assert!(Times::parse_pair(Some("2026-12-02T10:00"), Some("2026-12-02T09:00")).is_err());
        assert!(Times::parse_pair(Some("2026-12-02"), Some("2026-12-02T09:00")).is_err());
        assert!(Times::parse_pair(Some("2026-12-02T10:00"), None).is_err());
        assert_eq!(Times::parse_pair(None, None), Ok(None));
        let long = EventFields {
            title: Some("x".repeat(MAX_TITLE + 1)),
            ..Default::default()
        };
        assert!(
            new_event(
                "u",
                &long,
                times("2026-12-02", "2026-12-03"),
                Auckland,
                now()
            )
            .is_err()
        );
    }
}
