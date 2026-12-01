//! DATE / DATE-TIME / DURATION values and time zone resolution.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone};
use chrono_tz::Tz;

use super::{Component, Property};

/// A DATE or DATE-TIME value resolved to a concrete zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// An all-day (floating) date.
    Date(NaiveDate),
    /// A point in time, kept in the zone it was written in (so recurrence
    /// expansion follows that zone's DST rules).
    DateTime(DateTime<Tz>),
}

impl When {
    /// The instant in the display zone; dates start at local midnight there.
    pub fn instant(self, display: Tz) -> DateTime<Tz> {
        match self {
            When::Date(d) => localize(display, d.and_time(NaiveTime::MIN)),
            When::DateTime(dt) => dt.with_timezone(&display),
        }
    }
}

/// Maps TZIDs found in a calendar object to IANA zones.
///
/// Most clients use IANA names directly. Some (Thunderbird, Outlook) use
/// custom TZIDs with a VTIMEZONE carrying `X-LIC-LOCATION`. Anything we
/// can't identify falls back to the configured zone, which in a
/// single-time-zone deployment is almost always what was meant.
pub struct TzResolver {
    default: Tz,
    aliases: HashMap<String, Tz>,
}

impl TzResolver {
    pub fn new(default: Tz, calendar: &Component) -> Self {
        let mut aliases = HashMap::new();
        for vtz in calendar.children("VTIMEZONE") {
            let Some(tzid) = vtz.prop("TZID").map(|p| p.value.clone()) else {
                continue;
            };
            if parse_iana(&tzid).is_some() {
                continue;
            }
            if let Some(zone) = vtz
                .prop("X-LIC-LOCATION")
                .and_then(|p| parse_iana(&p.value))
            {
                aliases.insert(tzid, zone);
            }
        }
        Self { default, aliases }
    }

    pub fn default_zone(&self) -> Tz {
        self.default
    }

    pub fn zone(&self, tzid: Option<&str>) -> Tz {
        let Some(tzid) = tzid else {
            return self.default;
        };
        parse_iana(tzid)
            .or_else(|| self.aliases.get(tzid).copied())
            .unwrap_or_else(|| {
                tracing::debug!(tzid, fallback = %self.default, "unknown TZID");
                self.default
            })
    }
}

/// `Europe/Berlin`, or a prefixed form like `/mozilla.org/20050126_1/Europe/Berlin`.
fn parse_iana(tzid: &str) -> Option<Tz> {
    let tzid = tzid.trim().trim_matches('"');
    if let Ok(tz) = tzid.parse() {
        return Some(tz);
    }
    tzid.match_indices('/')
        .find_map(|(i, _)| tzid[i + 1..].parse().ok())
}

/// Parse a single DATE or DATE-TIME property (DTSTART, DTEND, DUE, RECURRENCE-ID, …).
pub fn parse_when(prop: &Property, tz: &TzResolver) -> Option<When> {
    parse_value(prop.value.split(',').next()?, prop, tz)
}

/// Parse a multi-valued property (EXDATE, RDATE). PERIOD values contribute their start.
pub fn parse_when_list(prop: &Property, tz: &TzResolver) -> Vec<When> {
    prop.value
        .split(',')
        .filter_map(|v| parse_value(v.split('/').next().unwrap_or(v), prop, tz))
        .collect()
}

fn parse_value(raw: &str, prop: &Property, tz: &TzResolver) -> Option<When> {
    let raw = raw.trim();
    let is_date = prop
        .param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"))
        || (raw.len() == 8 && raw.bytes().all(|b| b.is_ascii_digit()));
    if is_date {
        return NaiveDate::parse_from_str(raw, "%Y%m%d")
            .ok()
            .map(When::Date);
    }
    if let Some(utc) = raw.strip_suffix(['Z', 'z']) {
        let ndt = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok()?;
        return Some(When::DateTime(chrono_tz::UTC.from_utc_datetime(&ndt)));
    }
    let ndt = NaiveDateTime::parse_from_str(raw, "%Y%m%dT%H%M%S").ok()?;
    Some(When::DateTime(localize(tz.zone(prop.param("TZID")), ndt)))
}

/// Interpret a wall-clock time in a zone. Ambiguous times (DST fall-back)
/// take the first occurrence; non-existent times (spring-forward gap) are
/// moved forward by the gap, as RFC 5545 §3.3.5 specifies.
pub fn localize(zone: Tz, ndt: NaiveDateTime) -> DateTime<Tz> {
    if let Some(dt) = zone.from_local_datetime(&ndt).earliest() {
        return dt;
    }
    for minutes in (15..=180).step_by(15) {
        if let Some(dt) = zone
            .from_local_datetime(&(ndt + TimeDelta::minutes(minutes)))
            .earliest()
        {
            return dt;
        }
    }
    zone.from_utc_datetime(&ndt)
}

/// An instant in the UTC DATE-TIME form, `YYYYMMDDTHHMMSSZ`.
pub fn format_utc<Z: TimeZone>(t: DateTime<Z>) -> String {
    t.with_timezone(&chrono::Utc)
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// The calendar date of a DATE or DATE-TIME (in the zone it was written in).
pub fn date_of(w: When) -> NaiveDate {
    match w {
        When::Date(d) => d,
        When::DateTime(dt) => dt.date_naive(),
    }
}

/// Parse an RFC 5545 DURATION such as `PT1H30M`, `P1D`, `-PT15M`, `P2W`.
pub fn parse_duration(s: &str) -> Option<TimeDelta> {
    let s = s.trim();
    let (sign, s) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    let s = s.strip_prefix(['P', 'p'])?;
    let mut total = TimeDelta::zero();
    let mut num = String::new();
    let mut in_time = false;
    let mut any = false;
    for c in s.chars() {
        match c.to_ascii_uppercase() {
            'T' => in_time = true,
            d if d.is_ascii_digit() => num.push(d),
            unit => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                any = true;
                total += match (unit, in_time) {
                    ('W', false) => TimeDelta::weeks(n),
                    ('D', false) => TimeDelta::days(n),
                    ('H', true) => TimeDelta::hours(n),
                    ('M', true) => TimeDelta::minutes(n),
                    ('S', true) => TimeDelta::seconds(n),
                    _ => return None,
                };
            }
        }
    }
    (any && num.is_empty()).then_some(total * sign)
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveTime, Timelike};
    use chrono_tz::{America::New_York, Europe::Berlin, Pacific::Auckland};

    use super::*;
    use crate::ical::parse_calendar;

    fn prop(line_params: &[(&str, &str)], value: &str) -> Property {
        Property {
            name: "DTSTART".into(),
            params: line_params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            value: value.into(),
        }
    }

    fn resolver() -> TzResolver {
        TzResolver::new(Auckland, &Component::new("VCALENDAR"))
    }

    #[test]
    fn parses_value_forms() {
        let tz = resolver();
        assert_eq!(
            parse_when(&prop(&[("VALUE", "DATE")], "20261225"), &tz),
            Some(When::Date(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()))
        );
        let Some(When::DateTime(utc)) = parse_when(&prop(&[], "20261201T090000Z"), &tz) else {
            panic!()
        };
        assert_eq!(utc.timezone(), chrono_tz::UTC);
        let Some(When::DateTime(ny)) = parse_when(
            &prop(&[("TZID", "America/New_York")], "20261201T090000"),
            &tz,
        ) else {
            panic!()
        };
        assert_eq!(ny.timezone(), New_York);
        assert_eq!(ny.hour(), 9);
        // Floating → configured zone.
        let Some(When::DateTime(f)) = parse_when(&prop(&[], "20261201T090000"), &tz) else {
            panic!()
        };
        assert_eq!(f.timezone(), Auckland);
        assert_eq!(parse_when(&prop(&[], "garbage"), &tz), None);
    }

    #[test]
    fn resolves_custom_tzids() {
        let cal = parse_calendar(
            "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:W. Europe Standard Time\nX-LIC-LOCATION:Europe/Berlin\nEND:VTIMEZONE\nEND:VCALENDAR\n",
        )
        .unwrap();
        let tz = TzResolver::new(Auckland, &cal);
        assert_eq!(tz.zone(Some("W. Europe Standard Time")), Berlin);
        assert_eq!(
            tz.zone(Some("/mozilla.org/20050126_1/Europe/Berlin")),
            Berlin
        );
        assert_eq!(tz.zone(Some("Totally Made Up")), Auckland);
        assert_eq!(tz.zone(None), Auckland);
    }

    #[test]
    fn exdate_lists() {
        let p = Property {
            name: "EXDATE".into(),
            params: vec![("TZID".into(), "Pacific/Auckland".into())],
            value: "20261201T090000,20261208T090000".into(),
        };
        assert_eq!(parse_when_list(&p, &resolver()).len(), 2);
    }

    #[test]
    fn dst_gap_and_overlap() {
        let d = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(); // US spring forward at 02:00
        let gap = localize(
            New_York,
            d.and_time(NaiveTime::from_hms_opt(2, 30, 0).unwrap()),
        );
        assert_eq!(gap.hour(), 3);
        let d = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(); // US fall back at 02:00
        let amb = localize(
            New_York,
            d.and_time(NaiveTime::from_hms_opt(1, 30, 0).unwrap()),
        );
        assert_eq!(amb.offset().to_string(), "EDT");
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("PT1H30M"), Some(TimeDelta::minutes(90)));
        assert_eq!(parse_duration("P1D"), Some(TimeDelta::days(1)));
        assert_eq!(parse_duration("P2W"), Some(TimeDelta::weeks(2)));
        assert_eq!(parse_duration("-PT15M"), Some(TimeDelta::minutes(-15)));
        assert_eq!(parse_duration("P1DT12H"), Some(TimeDelta::hours(36)));
        assert_eq!(parse_duration("PT"), None);
        assert_eq!(parse_duration("P1H"), None);
        assert_eq!(parse_duration("1H"), None);
    }
}
