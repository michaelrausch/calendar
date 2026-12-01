//! Generate a VTIMEZONE for an IANA zone from the tz database.
//!
//! RFC 5545 requires a VTIMEZONE for every TZID used in an object. Rather than
//! shipping a static file, we scan the zone's UTC offsets and emit every
//! transition in a fixed window as STANDARD/DAYLIGHT observances (DTSTART for
//! the first, RDATE for the rest). That's exact for any zone, including ones
//! whose rules changed over the years, at the cost of a few KB per object.

use std::{collections::BTreeMap, sync::OnceLock};

use chrono::{DateTime, Duration, NaiveDate, Offset, TimeZone, Utc};
use chrono_tz::{OffsetComponents, OffsetName, Tz};

use super::{Component, Property};

const FIRST_YEAR: i32 = 2000;
const LAST_YEAR: i32 = 2040;

/// The VTIMEZONE for `tz`, computed once per zone and cached.
pub fn vtimezone(tz: Tz) -> Component {
    static CACHE: OnceLock<std::sync::Mutex<BTreeMap<String, Component>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().expect("vtimezone cache poisoned");
    cache
        .entry(tz.name().to_owned())
        .or_insert_with(|| build(tz))
        .clone()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Observance {
    daylight: bool,
    from_secs: i32,
    to_secs: i32,
    name: Option<String>,
}

fn build(tz: Tz) -> Component {
    let mut vtz = Component::new("VTIMEZONE");
    vtz.properties.push(prop("TZID", tz.name()));
    vtz.properties.push(prop("X-LIC-LOCATION", tz.name()));

    // Group transitions by observance; keep onsets (in local time before the change) in order.
    let mut groups: BTreeMap<Observance, Vec<String>> = BTreeMap::new();
    for (at, from, to) in transitions(tz) {
        let offset = tz.offset_from_utc_datetime(&at.naive_utc());
        let obs = Observance {
            daylight: offset.dst_offset() != Duration::zero(),
            from_secs: from,
            to_secs: to,
            name: offset.abbreviation().map(str::to_owned),
        };
        let onset = (at.naive_utc() + Duration::seconds(i64::from(from)))
            .format("%Y%m%dT%H%M%S")
            .to_string();
        groups.entry(obs).or_default().push(onset);
    }

    if groups.is_empty() {
        // A fixed-offset zone (or no changes in the window): one STANDARD observance.
        let offset = tz.offset_from_utc_datetime(&Utc::now().naive_utc());
        let secs = offset.fix().local_minus_utc();
        let obs = Observance {
            daylight: false,
            from_secs: secs,
            to_secs: secs,
            name: offset.abbreviation().map(str::to_owned),
        };
        groups.insert(obs, vec!["19700101T000000".into()]);
    }

    for (obs, onsets) in groups {
        let mut c = Component::new(if obs.daylight { "DAYLIGHT" } else { "STANDARD" });
        c.properties.push(prop("DTSTART", &onsets[0]));
        if onsets.len() > 1 {
            c.properties.push(prop("RDATE", &onsets[1..].join(",")));
        }
        c.properties
            .push(prop("TZOFFSETFROM", &format_offset(obs.from_secs)));
        c.properties
            .push(prop("TZOFFSETTO", &format_offset(obs.to_secs)));
        if let Some(name) = obs.name {
            c.properties.push(prop("TZNAME", &name));
        }
        vtz.components.push(c);
    }
    vtz
}

/// Every instant in the window where the UTC offset changes: (instant, old offset, new offset).
fn transitions(tz: Tz) -> Vec<(DateTime<Utc>, i32, i32)> {
    let offset_at = |t: DateTime<Utc>| {
        tz.offset_from_utc_datetime(&t.naive_utc())
            .fix()
            .local_minus_utc()
    };
    let start = utc_midnight(FIRST_YEAR, 1, 1);
    let end = utc_midnight(LAST_YEAR + 1, 1, 1);

    let mut out = Vec::new();
    let mut prev_t = start;
    let mut prev = offset_at(start);
    let mut t = start;
    while t < end {
        t += Duration::hours(1);
        let now = offset_at(t);
        if now != prev {
            // Binary-search the exact second of the change within the hour.
            let (mut lo, mut hi) = (prev_t, t);
            while hi - lo > Duration::seconds(1) {
                let mid = lo + (hi - lo) / 2;
                if offset_at(mid) == prev {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            out.push((hi, prev, now));
            prev = now;
        }
        prev_t = t;
    }
    out
}

fn utc_midnight(y: i32, m: u32, d: u32) -> DateTime<Utc> {
    Utc.from_utc_datetime(
        &NaiveDate::from_ymd_opt(y, m, d)
            .expect("valid date")
            .and_hms_opt(0, 0, 0)
            .expect("valid time"),
    )
}

/// `+1300`, `-0330`, or `+053746` when there are seconds.
fn format_offset(secs: i32) -> String {
    let sign = if secs < 0 { '-' } else { '+' };
    let a = secs.unsigned_abs();
    let (h, m, s) = (a / 3600, (a % 3600) / 60, a % 60);
    if s == 0 {
        format!("{sign}{h:02}{m:02}")
    } else {
        format!("{sign}{h:02}{m:02}{s:02}")
    }
}

fn prop(name: &str, value: &str) -> Property {
    Property {
        name: name.into(),
        params: vec![],
        value: value.into(),
    }
}

#[cfg(test)]
mod tests {
    use chrono_tz::{Asia::Kolkata, Pacific::Auckland};

    use super::*;

    #[test]
    fn auckland_has_both_observances_with_correct_onsets() {
        let vtz = vtimezone(Auckland);
        assert_eq!(vtz.text("TZID").unwrap(), "Pacific/Auckland");
        let daylight = vtz.children("DAYLIGHT").next().unwrap();
        let standard = vtz.children("STANDARD").next().unwrap();
        assert_eq!(daylight.prop("TZOFFSETFROM").unwrap().value, "+1200");
        assert_eq!(daylight.prop("TZOFFSETTO").unwrap().value, "+1300");
        assert_eq!(daylight.text("TZNAME").unwrap(), "NZDT");
        assert_eq!(standard.prop("TZOFFSETTO").unwrap().value, "+1200");
        // 2026: DST ends Sun 5 April at 03:00 NZDT, starts Sun 27 September at 02:00 NZST.
        assert!(
            standard
                .prop("RDATE")
                .unwrap()
                .value
                .contains("20260405T030000")
        );
        assert!(
            daylight
                .prop("RDATE")
                .unwrap()
                .value
                .contains("20260927T020000")
        );
    }

    #[test]
    fn fixed_zone_gets_a_single_standard() {
        let vtz = vtimezone(Kolkata);
        assert_eq!(vtz.children("DAYLIGHT").count(), 0);
        let std: Vec<_> = vtz.children("STANDARD").collect();
        assert_eq!(std.len(), 1);
        assert_eq!(std[0].prop("TZOFFSETTO").unwrap().value, "+0530");
    }

    #[test]
    fn offsets_format() {
        assert_eq!(format_offset(13 * 3600), "+1300");
        assert_eq!(format_offset(-(3 * 3600 + 1800)), "-0330");
        assert_eq!(format_offset(5 * 3600 + 37 * 60 + 46), "+053746");
    }
}
