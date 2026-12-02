//! Creating and editing VEVENTs (see [`crate::edit`] for what all edits share).

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::{
    edit::{
        EditError, MAX_DESCRIPTION, MAX_LOCATION, MAX_TITLE, PRODID, check_len, check_rule,
        clean_rule, ensure_vtimezone, invalid, parse_local, touch,
    },
    ical::{
        Component, Property, new_calendar,
        time::{TzResolver, format_utc, parse_when},
    },
    model::Local,
};

/// Text fields of an event. `None` leaves a field alone; an empty string clears it.
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
pub struct EventFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Busy (`true`, the default) or free: whether the event blocks the time (`TRANSP`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy: Option<bool>,
    /// How the event repeats, as an RRULE value (`FREQ=WEEKLY;BYDAY=MO`);
    /// `""` stops it repeating.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
}

impl EventFields {
    pub(crate) fn validate(&self) -> Result<(), EditError> {
        check_len(self.title.as_deref(), MAX_TITLE, "the title")?;
        check_len(self.location.as_deref(), MAX_LOCATION, "the location")?;
        check_len(self.description.as_deref(), MAX_DESCRIPTION, "the description")?;
        match self.repeat.as_deref().map(clean_rule) {
            Some(rule) if !rule.is_empty() => check_rule(&rule),
            _ => Ok(()),
        }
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
            (Some(s), Some(e)) => Self::new(parse_local(s)?, parse_local(e)?).map(Some),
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
    let mut cal = new_calendar(PRODID);

    let mut ev = Component::new("VEVENT");
    ev.properties.push(Property::new("UID", uid));
    ev.properties.push(Property::new("CREATED", format_utc(now)));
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
    occurrence: Option<Local>,
    tz: Tz,
    now: DateTime<Utc>,
) -> Result<(), EditError> {
    fields.validate()?;
    let Some(master) = cal.master("VEVENT") else {
        return invalid("this calendar object has no editable event");
    };
    // For a series, `times` are the new times of the occurrence the user edited
    // (which started at `occurrence`): the whole series moves by the same amount.
    let times = match times {
        Some(t) if crate::recurrence::is_recurring(master) => {
            let one_off_changes = cal.children("VEVENT").any(|c| c.prop("RECURRENCE-ID").is_some())
                || master.prop("EXDATE").is_some()
                || master.prop("RDATE").is_some();
            if one_off_changes {
                return invalid(
                    "this series has changed or skipped occurrences, so its time can't be changed here",
                );
            }
            let resolver = TzResolver::new(tz, cal);
            let start = master
                .prop("DTSTART")
                .and_then(|p| parse_when(p, &resolver))
                .map(|w| Local::from_when(w, tz));
            let Some(start) = start else {
                return invalid("this series has no start time");
            };
            Some(series_times(t, start, occurrence)?)
        }
        other => other,
    };
    let ev = cal.master_mut("VEVENT").expect("master checked above");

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

/// The master's new times when the occurrence that started at `occurrence`
/// (the master's own start if not given) is moved to `new`: the series shifts by
/// the same amount and keeps the new length.
fn series_times(new: Times, master: Local, occurrence: Option<Local>) -> Result<Times, EditError> {
    let occurrence = occurrence.unwrap_or(master);
    let (start, end) = match (master, occurrence, new.start, new.end) {
        (Local::Date(m), Local::Date(o), Local::Date(s), Local::Date(e)) => {
            let start = m + (s - o);
            (Local::Date(start), Local::Date(start + (e - s)))
        }
        (Local::DateTime(m), Local::DateTime(o), Local::DateTime(s), Local::DateTime(e)) => {
            let start = m + (s - o);
            (Local::DateTime(start), Local::DateTime(start + (e - s)))
        }
        _ => return invalid("a repeating event can't change between all-day and timed"),
    };
    Times::new(start, end)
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
    if let Some(busy) = fields.busy {
        ev.set(Property::new("TRANSP", if busy { "OPAQUE" } else { "TRANSPARENT" }));
    }
    if let Some(rule) = fields.repeat.as_deref().map(clean_rule) {
        if rule.is_empty() {
            ev.remove("RRULE");
        } else {
            ev.set(Property::new("RRULE", rule));
        }
    }
}

fn write_times(ev: &mut Component, times: Times, tz: Tz) {
    ev.remove("DURATION");
    ev.remove("DTEND");
    ev.set(times.start.to_property("DTSTART", tz));
    ev.insert_after("DTSTART", times.end.to_property("DTEND", tz));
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
            None,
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
        edit_event(&mut cal, &fields, None, None, Auckland, now()).unwrap();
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
    fn retiming_a_series_shifts_every_occurrence() {
        // Weekly on Tuesdays 09:00-10:00 Auckland (20:00Z the evening before).
        let mut cal = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\nDTSTART;TZID=Pacific/Auckland:20261201T090000\nDTEND;TZID=Pacific/Auckland:20261201T100000\nRRULE:FREQ=WEEKLY\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        // The user edited the 8 Dec occurrence: 09:00 -> 10:30, now 90 minutes long.
        edit_event(
            &mut cal,
            &fields("Weekly"),
            Some(times("2026-12-08T10:30", "2026-12-08T12:00")),
            Local::parse("2026-12-08T09:00"),
            Auckland,
            now(),
        )
        .unwrap();
        let ics = cal.to_ics();
        assert!(ics.contains("DTSTART;TZID=Pacific/Auckland:20261201T103000\r\n"), "{ics}");
        assert!(ics.contains("DTEND;TZID=Pacific/Auckland:20261201T120000\r\n"), "{ics}");
        assert!(ics.contains("RRULE:FREQ=WEEKLY"));
        // Moving the occurrence to another day moves the series' start by that many days.
        edit_event(
            &mut cal,
            &fields("Weekly"),
            Some(times("2026-12-10T10:30", "2026-12-10T12:00")),
            Local::parse("2026-12-08T10:30"),
            Auckland,
            now(),
        )
        .unwrap();
        assert!(cal.to_ics().contains("DTSTART;TZID=Pacific/Auckland:20261203T103000\r\n"));
    }

    #[test]
    fn refuses_retiming_a_series_with_exceptions_or_a_kind_change() {
        let mut skipped = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\nDTSTART:20261201T200000Z\nRRULE:FREQ=DAILY\nEXDATE:20261202T200000Z\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        let err = edit_event(
            &mut skipped,
            &fields("x"),
            Some(times("2026-12-02T10:00", "2026-12-02T11:00")),
            None,
            Auckland,
            now(),
        )
        .unwrap_err();
        assert!(err.0.contains("skipped"), "{}", err.0);

        let mut cal = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\nDTSTART:20261201T200000Z\nRRULE:FREQ=DAILY\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        let err = edit_event(&mut cal, &fields("x"), Some(times("2026-12-02", "2026-12-03")), None, Auckland, now()).unwrap_err();
        assert!(err.0.contains("all-day"), "{}", err.0);
        // Renaming the series is fine.
        edit_event(&mut cal, &fields("Daily"), None, None, Auckland, now()).unwrap();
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
