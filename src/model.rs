//! Shapes shared by the event and task APIs.

use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeDelta};
use chrono_tz::Tz;
use serde::{Serialize, Serializer};

use crate::ical::{
    Property,
    time::{When, localize},
};

/// A wall-clock value in the configured zone, as the API sends it:
/// `"2026-12-01"` for all-day values, `"2026-12-01T09:00:00"` otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Local {
    Date(NaiveDate),
    DateTime(NaiveDateTime),
}

impl Local {
    pub fn from_when(when: When, display: Tz) -> Self {
        match when {
            When::Date(d) => Local::Date(d),
            When::DateTime(dt) => Local::DateTime(dt.with_timezone(&display).naive_local()),
        }
    }

    /// Accepts `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM` or `YYYY-MM-DDTHH:MM:SS`.
    pub fn parse(s: &str) -> Option<Self> {
        if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
            return Some(Local::Date(d));
        }
        ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"]
            .iter()
            .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
            .map(Local::DateTime)
    }

    /// The instant this value starts at in the display zone (dates start at midnight).
    pub fn instant(self, display: Tz) -> DateTime<Tz> {
        match self {
            Local::Date(d) => When::Date(d).instant(display),
            Local::DateTime(dt) => localize(display, dt),
        }
    }

    /// The property as this app writes it: `VALUE=DATE` for dates, local time
    /// with `TZID=<zone>` otherwise.
    pub fn to_property(self, name: &str, tz: Tz) -> Property {
        match self {
            Local::Date(d) => {
                Property::new(name, d.format("%Y%m%d").to_string()).with_param("VALUE", "DATE")
            }
            Local::DateTime(dt) => Property::new(name, dt.format("%Y%m%dT%H%M%S").to_string())
                .with_param("TZID", tz.name()),
        }
    }
}

impl Serialize for Local {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Local::Date(d) => s.collect_str(&d.format("%Y-%m-%d")),
            Local::DateTime(dt) => s.collect_str(&dt.format("%Y-%m-%dT%H:%M:%S")),
        }
    }
}

/// A half-open time window `[start, end)` in the display zone.
#[derive(Debug, Clone, Copy)]
pub struct Range {
    pub start: DateTime<Tz>,
    pub end: DateTime<Tz>,
}

impl Range {
    /// Does an item spanning `[start, end)` overlap the window? Zero-length
    /// items count if they fall inside it.
    pub fn overlaps(&self, start: DateTime<Tz>, end: DateTime<Tz>) -> bool {
        if end <= start {
            return start >= self.start && start < self.end;
        }
        start < self.end && end > self.start
    }

    pub fn padded(&self, before: TimeDelta, after: TimeDelta) -> Range {
        Range {
            start: self.start - before,
            end: self.end + after,
        }
    }
}

/// Where a calendar object lives, for building API ids.
#[derive(Debug, Clone, Copy)]
pub struct ObjectRef<'a> {
    pub calendar: &'a str,
    pub resource: &'a str,
    pub etag: Option<&'a str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_parse_and_serialize() {
        let d = Local::parse("2026-12-01").unwrap();
        let t = Local::parse("2026-12-01T09:30").unwrap();
        assert_eq!(serde_json::to_string(&d).unwrap(), "\"2026-12-01\"");
        assert_eq!(
            serde_json::to_string(&t).unwrap(),
            "\"2026-12-01T09:30:00\""
        );
        assert_eq!(
            Local::parse("2026-12-01T09:30:15"),
            Some(Local::DateTime(
                NaiveDate::from_ymd_opt(2026, 12, 1)
                    .unwrap()
                    .and_hms_opt(9, 30, 15)
                    .unwrap()
            ))
        );
        assert_eq!(Local::parse("yesterday"), None);
    }
}
