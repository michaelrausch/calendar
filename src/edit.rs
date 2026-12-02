//! What writing events and tasks have in common.
//!
//! Edits change the parsed object in place: only the properties the user
//! touched are rewritten, so alarms, attendees and other clients' extensions
//! survive a round-trip through this app. See `events::edit` and `todos::edit`.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;

use crate::{
    ical::{Component, Property, time::format_utc, vtimezone::vtimezone},
    model::Local,
};

pub(crate) const MAX_TITLE: usize = 1_000;
pub(crate) const MAX_LOCATION: usize = 2_000;
pub(crate) const MAX_DESCRIPTION: usize = 50_000;
pub(crate) const PRODID: &str = "-//calendar-webui//EN";

/// A change the API refuses; the message is shown to the user.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct EditError(pub String);

pub(crate) fn invalid<T>(msg: impl Into<String>) -> Result<T, EditError> {
    Err(EditError(msg.into()))
}

/// Refuse a text longer than `max` characters. `what` names it in the message,
/// e.g. `"the title"` → "the title can be at most 1000 characters".
pub(crate) fn check_len(value: Option<&str>, max: usize, what: &str) -> Result<(), EditError> {
    match value {
        Some(s) if s.chars().count() > max => {
            invalid(format!("{what} can be at most {max} characters"))
        }
        _ => Ok(()),
    }
}

/// [`check_len`] for text that must be given: blank is refused too.
pub(crate) fn check_required(value: &str, max: usize, what: &str) -> Result<(), EditError> {
    if value.trim().is_empty() {
        return invalid(format!("{what} can't be empty"));
    }
    check_len(Some(value), max, what)
}

/// An API time value (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM[:SS]`).
pub(crate) fn parse_local(v: &str) -> Result<Local, EditError> {
    Local::parse(v)
        .ok_or_else(|| EditError(format!("{v:?} is not YYYY-MM-DD or YYYY-MM-DDTHH:MM")))
}

/// A repeat rule as stored: no `RRULE:` prefix, upper case, trimmed (`""` for none).
pub(crate) fn clean_rule(rule: &str) -> String {
    let rule = rule.trim();
    rule.strip_prefix("RRULE:")
        .unwrap_or(rule)
        .to_ascii_uppercase()
}

/// Refuse a repeat rule that is too long or that doesn't parse.
pub(crate) fn check_rule(rule: &str) -> Result<(), EditError> {
    if rule.len() > 300 {
        return invalid("the repeat rule is too long");
    }
    rule.parse::<rrule::RRule<rrule::Unvalidated>>()
        .map(|_| ())
        .map_err(|e| EditError(format!("the repeat rule {rule:?} isn't valid: {e}")))
}

/// Stamp a component as changed now.
pub(crate) fn touch(c: &mut Component, now: DateTime<Utc>) {
    c.set(Property::new("DTSTAMP", format_utc(now)));
    c.set(Property::new("LAST-MODIFIED", format_utc(now)));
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
