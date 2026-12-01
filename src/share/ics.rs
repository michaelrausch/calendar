//! The public `.ics` copy of a shared event.

use chrono::{DateTime, Utc};

use crate::ical::{Component, Property, new_calendar, time::format_utc};

/// What a shared copy keeps: the event itself, not alarms, attendees, the share
/// token or other clients' private properties.
const PUBLIC_PROPS: &[&str] = &[
    "UID",
    "DTSTAMP",
    "DTSTART",
    "DTEND",
    "DURATION",
    "RRULE",
    "RDATE",
    "EXDATE",
    "RECURRENCE-ID",
    "SUMMARY",
    "LOCATION",
    "DESCRIPTION",
    "URL",
    "STATUS",
    "SEQUENCE",
    "TRANSP",
    "GEO",
    "CATEGORIES",
    "CREATED",
    "LAST-MODIFIED",
];

pub fn public_ics(cal: &Component, now: DateTime<Utc>) -> String {
    let mut out = new_calendar("-//calendar//shared event//EN");
    out.properties.extend([
        Property::new("CALSCALE", "GREGORIAN"),
        Property::new("METHOD", "PUBLISH"),
    ]);
    for c in &cal.components {
        match c.name.as_str() {
            "VTIMEZONE" => out.components.push(c.clone()),
            "VEVENT" => {
                let mut ev = Component::new("VEVENT");
                ev.properties = c
                    .properties
                    .iter()
                    .filter(|p| PUBLIC_PROPS.iter().any(|k| p.name.eq_ignore_ascii_case(k)))
                    .cloned()
                    .collect();
                if ev.prop("DTSTAMP").is_none() {
                    ev.properties
                        .push(Property::new("DTSTAMP", format_utc(now)));
                }
                out.components.push(ev);
            }
            _ => {}
        }
    }
    out.to_ics()
}

/// A file name from the title: lower-case ASCII words joined by `-`.
pub(super) fn slug(title: &str) -> String {
    let mut s = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
        if s.len() >= 60 {
            break;
        }
    }
    let s = s.trim_end_matches('-');
    if s.is_empty() { "event".into() } else { s.to_owned() }
}
