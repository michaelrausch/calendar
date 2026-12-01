//! Expanding a VEVENT/VTODO's recurrence set into concrete occurrences.

use std::collections::HashSet;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, TimeZone};
use chrono_tz::Tz;
use rrule::{RRule, RRuleSet, Unvalidated};

use crate::{
    ical::{
        Component,
        time::{TzResolver, When, parse_duration, parse_when, parse_when_list},
    },
    model::Range,
};

/// Upper bound on occurrences produced for one series in one request.
const MAX_OCCURRENCES: u16 = 2000;

/// Start and end of one component, with a sensible default end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: When,
    pub end: When,
}

impl Span {
    /// DTSTART plus DTEND/DUE or DURATION (RFC 5545 §3.6.1 defaults when neither is given).
    pub fn of(c: &Component, end_prop: &str, tz: &TzResolver) -> Option<Span> {
        let start = parse_when(c.prop("DTSTART")?, tz)?;
        let explicit_end = c.prop(end_prop).and_then(|p| parse_when(p, tz));
        let duration = c.prop("DURATION").and_then(|p| parse_duration(&p.value));
        let end = match (start, explicit_end, duration) {
            (When::Date(s), Some(When::Date(e)), _) => When::Date(e.max(s)),
            // Mismatched value types: coerce the end to the start's kind.
            (When::Date(s), Some(When::DateTime(e)), _) => When::Date(e.date_naive().max(s)),
            (When::DateTime(s), Some(When::DateTime(e)), _) => When::DateTime(e.max(s)),
            (When::DateTime(s), Some(When::Date(e)), _) => When::DateTime(
                crate::ical::time::localize(s.timezone(), e.and_time(NaiveTime::MIN)).max(s),
            ),
            (When::Date(s), None, Some(d)) => When::Date(s + TimeDelta::days(d.num_days().max(1))),
            (When::DateTime(s), None, Some(d)) => When::DateTime(s + d.max(TimeDelta::zero())),
            (When::Date(s), None, None) => When::Date(s + TimeDelta::days(1)),
            (When::DateTime(s), None, None) => When::DateTime(s),
        };
        Some(Span { start, end })
    }

    pub fn is_all_day(&self) -> bool {
        matches!(self.start, When::Date(_))
    }

    /// Shift the span so that it starts at `start`, keeping its length.
    fn moved_to(&self, start: When) -> Span {
        let end = match (self.start, self.end, start) {
            (When::Date(s), When::Date(e), When::Date(n)) => When::Date(n + (e - s)),
            (When::DateTime(s), When::DateTime(e), When::DateTime(n)) => {
                When::DateTime(n + (e - s))
            }
            _ => start,
        };
        Span { start, end }
    }

    /// Start/end as instants in the display zone (all-day dates at local midnight).
    pub fn instants(&self, display: Tz) -> (DateTime<Tz>, DateTime<Tz>) {
        (instant(self.start, display), instant(self.end, display))
    }
}

pub fn instant(w: When, display: Tz) -> DateTime<Tz> {
    match w {
        When::Date(d) => crate::ical::time::localize(display, d.and_time(NaiveTime::MIN)),
        When::DateTime(dt) => dt.with_timezone(&display),
    }
}

/// Identity of one occurrence within a series, as RECURRENCE-ID would name it:
/// `YYYYMMDD` for all-day series, the UTC instant `YYYYMMDDTHHMMSSZ` otherwise.
pub fn recurrence_key(w: When, all_day_series: bool) -> String {
    match (w, all_day_series) {
        (When::Date(d), _) => d.format("%Y%m%d").to_string(),
        (When::DateTime(dt), true) => dt.date_naive().format("%Y%m%d").to_string(),
        (When::DateTime(dt), false) => dt
            .with_timezone(&chrono_tz::UTC)
            .format("%Y%m%dT%H%M%SZ")
            .to_string(),
    }
}

pub fn is_recurring(c: &Component) -> bool {
    c.prop("RRULE").is_some() || c.prop("RDATE").is_some()
}

/// Occurrences of `master` whose span overlaps `range`, minus EXDATEs and the
/// recurrence ids in `overridden`. Non-recurring components yield their one span
/// if it overlaps.
pub fn expand(
    master: &Component,
    span: Span,
    tz: &TzResolver,
    range: &Range,
    overridden: &HashSet<String>,
) -> Vec<(String, Span)> {
    let display = tz.default_zone();
    let all_day = span.is_all_day();
    let overlaps = |s: &Span| {
        let (a, b) = s.instants(display);
        range.overlaps(a, b)
    };

    if !is_recurring(master) {
        return if overlaps(&span) {
            vec![(recurrence_key(span.start, all_day), span)]
        } else {
            vec![]
        };
    }

    let excluded: HashSet<String> = master
        .props("EXDATE")
        .flat_map(|p| parse_when_list(p, tz))
        .map(|w| recurrence_key(w, all_day))
        .chain(overridden.iter().cloned())
        .collect();

    let starts = match occurrence_starts(master, span, tz, range) {
        Ok(starts) => starts,
        Err(e) => {
            let uid = master.text("UID").unwrap_or_default();
            tracing::warn!(%uid, error = %e, "could not expand recurrence; showing first occurrence only");
            vec![span.start]
        }
    };

    let mut seen = HashSet::new();
    starts
        .into_iter()
        .map(|start| (recurrence_key(start, all_day), span.moved_to(start)))
        .filter(|(key, s)| !excluded.contains(key) && seen.insert(key.clone()) && overlaps(s))
        .collect()
}

/// The recurrence set of `master` anchored at `start`, in the zone it expands in.
fn rule_set(
    master: &Component,
    start: When,
    tz: &TzResolver,
) -> Result<(rrule::Tz, RRuleSet), String> {
    let (series_tz, dtstart) = match start {
        // All-day series are expanded as UTC midnights and mapped back to dates.
        When::Date(d) => (
            rrule::Tz::UTC,
            rrule::Tz::UTC.from_utc_datetime(&d.and_time(NaiveTime::MIN)),
        ),
        When::DateTime(dt) => {
            let z = rrule::Tz::Tz(dt.timezone());
            (z, dt.with_timezone(&z))
        }
    };

    let mut set = RRuleSet::new(dtstart);
    let mut has_rule = false;
    for p in master.props("RRULE") {
        let value = normalize_until(&p.value, start);
        let rule: RRule<Unvalidated> = value
            .parse()
            .map_err(|e| format!("RRULE {:?}: {e}", p.value))?;
        set = set.rrule(
            rule.validate(dtstart)
                .map_err(|e| format!("RRULE {:?}: {e}", p.value))?,
        );
        has_rule = true;
    }
    if !has_rule {
        // With only RDATEs, DTSTART is still the first instance.
        set = set.rdate(dtstart);
    }
    for w in master.props("RDATE").flat_map(|p| parse_when_list(p, tz)) {
        let d = match w {
            When::Date(d) => series_tz.from_utc_datetime(&d.and_time(NaiveTime::MIN)),
            When::DateTime(dt) => dt.with_timezone(&series_tz),
        };
        set = set.rdate(d);
    }
    Ok((series_tz, set))
}

/// The first occurrence of a series after `anchor` (which is treated as the
/// series start), skipping EXDATEs. `None` when the series has ended.
pub fn next_after(c: &Component, anchor: When, tz: &TzResolver) -> Result<Option<When>, String> {
    let all_day = matches!(anchor, When::Date(_));
    let excluded: HashSet<String> = c
        .props("EXDATE")
        .flat_map(|p| parse_when_list(p, tz))
        .map(|w| recurrence_key(w, all_day))
        .collect();
    let (series_tz, set) = rule_set(c, anchor, tz)?;
    let after = match anchor {
        When::Date(d) => series_tz.from_utc_datetime(&d.and_time(NaiveTime::MIN)),
        When::DateTime(dt) => dt.with_timezone(&series_tz),
    } + TimeDelta::seconds(1);
    Ok(set
        .after(after)
        .all(64)
        .dates
        .into_iter()
        .map(|d| match anchor {
            When::Date(_) => When::Date(d.date_naive()),
            When::DateTime(dt) => When::DateTime(d.with_timezone(&dt.timezone())),
        })
        .find(|w| !excluded.contains(&recurrence_key(*w, all_day))))
}

fn occurrence_starts(
    master: &Component,
    span: Span,
    tz: &TzResolver,
    range: &Range,
) -> Result<Vec<When>, String> {
    let (series_tz, set) = rule_set(master, span.start, tz)?;

    // Widen the window: occurrences starting before the range can still overlap it,
    // and all-day UTC midnights may be a day off from local midnight.
    let length = match (span.start, span.end) {
        (When::Date(s), When::Date(e)) => TimeDelta::days((e - s).num_days()),
        (When::DateTime(s), When::DateTime(e)) => e - s,
        _ => TimeDelta::zero(),
    };
    let window = range.padded(length + TimeDelta::days(2), TimeDelta::days(2));
    let result = set
        .after(window.start.with_timezone(&series_tz))
        .before(window.end.with_timezone(&series_tz))
        .all(MAX_OCCURRENCES);
    if result.limited {
        tracing::warn!(uid = %master.text("UID").unwrap_or_default(), "recurrence expansion hit its limit");
    }

    Ok(result
        .dates
        .into_iter()
        .map(|d| match span.start {
            When::Date(_) => When::Date(d.date_naive()),
            When::DateTime(dt) => When::DateTime(d.with_timezone(&dt.timezone())),
        })
        .collect())
}

/// The rrule crate requires UNTIL in UTC whenever DTSTART has a zone. RFC 5545
/// also allows a DATE (all-day series) or a floating local time; convert those.
fn normalize_until(rule: &str, start: When) -> String {
    rule.split(';')
        .map(|part| {
            let Some(value) = part
                .strip_prefix("UNTIL=")
                .or_else(|| part.strip_prefix("until="))
            else {
                return part.to_owned();
            };
            if value.ends_with(['Z', 'z']) {
                return part.to_owned();
            }
            let until_utc = if let Ok(d) = NaiveDate::parse_from_str(value, "%Y%m%d") {
                match start {
                    // Inclusive of the whole UNTIL day.
                    When::Date(_) => chrono_tz::UTC
                        .from_utc_datetime(&d.and_hms_opt(23, 59, 59).expect("valid time")),
                    When::DateTime(dt) => crate::ical::time::localize(
                        dt.timezone(),
                        d.and_hms_opt(23, 59, 59).expect("valid time"),
                    )
                    .with_timezone(&chrono_tz::UTC),
                }
            } else if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S") {
                let zone = match start {
                    When::DateTime(dt) => dt.timezone(),
                    When::Date(_) => chrono_tz::UTC,
                };
                crate::ical::time::localize(zone, ndt).with_timezone(&chrono_tz::UTC)
            } else {
                return part.to_owned();
            };
            format!("UNTIL={}", until_utc.format("%Y%m%dT%H%M%SZ"))
        })
        .collect::<Vec<_>>()
        .join(";")
}

#[cfg(test)]
mod tests {
    use chrono_tz::{Europe::London, Pacific::Auckland};

    use super::*;
    use crate::{ical::parse_calendar, model::Local};

    fn range(start: &str, end: &str) -> Range {
        Range {
            start: Local::parse(start).unwrap().instant(Auckland),
            end: Local::parse(end).unwrap().instant(Auckland),
        }
    }

    fn expand_str(ics_event: &str, r: Range) -> Vec<(String, Span)> {
        let cal = parse_calendar(&format!("BEGIN:VCALENDAR\n{ics_event}END:VCALENDAR\n")).unwrap();
        let tz = TzResolver::new(Auckland, &cal);
        let ev = cal.children("VEVENT").next().unwrap();
        let span = Span::of(ev, "DTEND", &tz).unwrap();
        expand(ev, span, &tz, &r, &HashSet::new())
    }

    fn local_starts(v: &[(String, Span)]) -> Vec<String> {
        v.iter()
            .map(|(_, s)| {
                serde_json::to_value(Local::from_when(s.start, Auckland))
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn default_spans() {
        let tz = TzResolver::new(Auckland, &Component::new("VCALENDAR"));
        let cal = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART;VALUE=DATE:20261201\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20261201T090000Z\nDURATION:PT45M\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        let mut evs = cal.children("VEVENT");
        let a = Span::of(evs.next().unwrap(), "DTEND", &tz).unwrap();
        assert_eq!(
            a.end,
            When::Date(NaiveDate::from_ymd_opt(2026, 12, 2).unwrap())
        );
        let b = Span::of(evs.next().unwrap(), "DTEND", &tz).unwrap();
        let (s, e) = b.instants(Auckland);
        assert_eq!(e - s, TimeDelta::minutes(45));
    }

    #[test]
    fn weekly_with_exdate_in_window() {
        let ev = "BEGIN:VEVENT\nUID:w\nDTSTART;TZID=Pacific/Auckland:20261102T090000\nDTEND;TZID=Pacific/Auckland:20261102T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE\nEXDATE;TZID=Pacific/Auckland:20261104T090000\nEND:VEVENT\n";
        let got = expand_str(ev, range("2026-11-01", "2026-11-15"));
        assert_eq!(
            local_starts(&got),
            [
                "2026-11-02T09:00:00",
                "2026-11-09T09:00:00",
                "2026-11-11T09:00:00"
            ]
        );
        assert_eq!(got[0].0, "20261101T200000Z");
    }

    #[test]
    fn keeps_wall_clock_across_dst() {
        // London switches to BST on 2026-03-29; a 09:00 London meeting stays at 09:00 London.
        let ev = "BEGIN:VEVENT\nUID:d\nDTSTART;TZID=Europe/London:20260325T090000\nRRULE:FREQ=DAILY;COUNT=10\nEND:VEVENT\n";
        let got = expand_str(ev, range("2026-03-26", "2026-04-02"));
        let london: Vec<_> = got
            .iter()
            .map(|(_, s)| match s.start {
                When::DateTime(dt) => dt.with_timezone(&London).format("%H:%M").to_string(),
                _ => panic!(),
            })
            .collect();
        assert!(london.iter().all(|t| t == "09:00"), "{london:?}");
    }

    #[test]
    fn all_day_yearly_with_date_until() {
        let ev = "BEGIN:VEVENT\nUID:b\nDTSTART;VALUE=DATE:20201225\nDTEND;VALUE=DATE:20201226\nRRULE:FREQ=YEARLY;UNTIL=20261225\nEND:VEVENT\n";
        let got = expand_str(ev, range("2026-12-01", "2027-01-01"));
        assert_eq!(local_starts(&got), ["2026-12-25"]);
        assert_eq!(got[0].0, "20261225");
        assert!(
            expand_str(ev, range("2027-12-01", "2028-01-01")).is_empty(),
            "UNTIL is respected"
        );
    }

    #[test]
    fn floating_until_with_zoned_start() {
        let ev = "BEGIN:VEVENT\nUID:f\nDTSTART;TZID=Pacific/Auckland:20261201T090000\nRRULE:FREQ=DAILY;UNTIL=20261203T090000\nEND:VEVENT\n";
        assert_eq!(expand_str(ev, range("2026-12-01", "2026-12-10")).len(), 3);
    }

    #[test]
    fn long_event_starting_before_range_is_included() {
        let ev = "BEGIN:VEVENT\nUID:l\nDTSTART;VALUE=DATE:20261128\nDTEND;VALUE=DATE:20261205\nRRULE:FREQ=MONTHLY;COUNT=2\nEND:VEVENT\n";
        assert_eq!(
            local_starts(&expand_str(ev, range("2026-12-01", "2026-12-08"))),
            ["2026-11-28"]
        );
    }

    #[test]
    fn rdate_only_includes_dtstart() {
        let ev = "BEGIN:VEVENT\nUID:r\nDTSTART:20261201T000000Z\nRDATE:20261203T000000Z,20261205T000000Z\nEND:VEVENT\n";
        assert_eq!(expand_str(ev, range("2026-11-01", "2027-01-01")).len(), 3);
    }

    #[test]
    fn bad_rule_falls_back_to_first_occurrence() {
        let ev =
            "BEGIN:VEVENT\nUID:x\nDTSTART:20261201T000000Z\nRRULE:FREQ=SOMETIMES\nEND:VEVENT\n";
        assert_eq!(expand_str(ev, range("2026-11-01", "2027-01-01")).len(), 1);
    }

    #[test]
    fn until_normalisation() {
        let start = When::Date(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert_eq!(
            normalize_until("FREQ=DAILY;UNTIL=20260105", start),
            "FREQ=DAILY;UNTIL=20260105T235959Z"
        );
        assert_eq!(
            normalize_until("FREQ=DAILY;UNTIL=20260105T000000Z", start),
            "FREQ=DAILY;UNTIL=20260105T000000Z"
        );
        assert_eq!(
            normalize_until("FREQ=DAILY;COUNT=3", start),
            "FREQ=DAILY;COUNT=3"
        );
    }
}
