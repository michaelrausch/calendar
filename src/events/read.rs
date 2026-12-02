//! VEVENT resources → expanded occurrences for the API.

use std::collections::{BTreeMap, HashSet};

use chrono::DateTime;
use chrono_tz::Tz;
use serde::Serialize;

use crate::{
    ical::{
        Component,
        time::{TzResolver, parse_when},
    },
    model::{Local, ObjectRef, Range},
    recurrence::{self, Span, recurrence_key},
    share,
};

#[derive(Debug, Clone, Serialize)]
pub struct Occurrence {
    /// Unique per occurrence: `calendar/resource/recurrence-key`.
    pub id: String,
    pub calendar: String,
    pub resource: String,
    pub uid: String,
    /// Identifies this occurrence within its series (only for recurring events).
    pub recurrence_id: Option<String>,
    pub title: String,
    pub location: Option<String>,
    pub description: Option<String>,
    pub start: Local,
    pub end: Local,
    pub all_day: bool,
    pub recurring: bool,
    /// The series' RRULE (`FREQ=WEEKLY;BYDAY=MO`), for repeating events.
    pub repeat: Option<String>,
    /// Does the event block the time (`TRANSP` isn't `TRANSPARENT`)?
    pub busy: bool,
    pub status: Option<String>,
    pub etag: Option<String>,
    /// Path of the public share page (`/e/...`) when the event has been shared.
    pub share_url: Option<String>,
    #[serde(skip)]
    pub sort_key: DateTime<Tz>,
}

/// All occurrences of all VEVENTs in one calendar object that overlap `range`.
pub fn occurrences(cal: &Component, obj: ObjectRef, display: Tz, range: &Range) -> Vec<Occurrence> {
    let tz = TzResolver::new(display, cal);
    let share_url = share::token_of(cal).map(|t| share::share_path(obj.calendar, obj.resource, &t));

    // One object normally holds one UID: a master plus any overridden instances.
    let mut series: BTreeMap<String, (Option<&Component>, Vec<&Component>)> = BTreeMap::new();
    for ev in cal.children("VEVENT") {
        let entry = series
            .entry(ev.text("UID").unwrap_or_default())
            .or_default();
        if ev.prop("RECURRENCE-ID").is_some() {
            entry.1.push(ev);
        } else {
            entry.0 = Some(ev);
        }
    }

    let mut out = Vec::new();
    for (uid, (master, overrides)) in series {
        let ctx = Ctx {
            obj,
            uid: &uid,
            display,
            share_url: &share_url,
            repeat: master.and_then(|m| m.text("RRULE")),
        };
        let master_span = master.and_then(|m| Span::of(m, "DTEND", &tz));
        let all_day_series = master_span.is_some_and(|s| s.is_all_day());

        let override_keys: Vec<Option<String>> = overrides
            .iter()
            .map(|o| {
                o.prop("RECURRENCE-ID")
                    .and_then(|p| parse_when(p, &tz))
                    .map(|w| recurrence_key(w, all_day_series))
            })
            .collect();
        let overridden: HashSet<String> = override_keys.iter().flatten().cloned().collect();

        if let (Some(master), Some(span)) = (master, master_span) {
            let recurring = recurrence::is_recurring(master);
            for (key, span) in recurrence::expand(master, span, &tz, range, &overridden) {
                out.push(ctx.occurrence(master, span, key, recurring));
            }
        }

        for (ov, key) in overrides.into_iter().zip(override_keys) {
            let Some(span) = Span::of(ov, "DTEND", &tz) else {
                continue;
            };
            if ov
                .text("STATUS")
                .is_some_and(|s| s.eq_ignore_ascii_case("CANCELLED"))
            {
                continue;
            }
            let (s, e) = span.instants(display);
            if range.overlaps(s, e) {
                let key = key.unwrap_or_else(|| recurrence_key(span.start, all_day_series));
                out.push(ctx.occurrence(ov, span, key, true));
            }
        }
    }
    out
}

/// What every occurrence of one series shares.
struct Ctx<'a> {
    obj: ObjectRef<'a>,
    uid: &'a str,
    display: Tz,
    share_url: &'a Option<String>,
    repeat: Option<String>,
}

impl Ctx<'_> {
    fn occurrence(&self, ev: &Component, span: Span, key: String, recurring: bool) -> Occurrence {
        let Ctx {
            obj,
            uid,
            display,
            share_url,
            ref repeat,
        } = *self;
        Occurrence {
            id: format!("{}/{}/{}", obj.calendar, obj.resource, key),
            calendar: obj.calendar.to_owned(),
            resource: obj.resource.to_owned(),
            uid: uid.to_owned(),
            recurrence_id: recurring.then_some(key),
            title: ev.text("SUMMARY").unwrap_or_default(),
            location: ev.text("LOCATION"),
            description: ev.text("DESCRIPTION"),
            start: Local::from_when(span.start, display),
            end: Local::from_when(span.end, display),
            all_day: span.is_all_day(),
            recurring,
            repeat: repeat.clone().filter(|_| recurring),
            busy: !ev
                .text("TRANSP")
                .is_some_and(|t| t.eq_ignore_ascii_case("TRANSPARENT")),
            status: ev.text("STATUS").map(|s| s.to_ascii_uppercase()),
            etag: obj.etag.map(str::to_owned),
            share_url: share_url.clone(),
            sort_key: span.instants(display).0,
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono_tz::Pacific::Auckland;

    use super::*;
    use crate::ical::parse_calendar;

    const OBJ: ObjectRef = ObjectRef {
        calendar: "work",
        resource: "abc.ics",
        etag: Some("\"e1\""),
    };

    fn range(a: &str, b: &str) -> Range {
        Range {
            start: Local::parse(a).unwrap().instant(Auckland),
            end: Local::parse(b).unwrap().instant(Auckland),
        }
    }

    #[test]
    fn single_event_converted_to_display_zone() {
        let cal = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:u1\nSUMMARY:Call\\, NY\nDTSTART;TZID=America/New_York:20261201T150000\nDTEND;TZID=America/New_York:20261201T160000\nLOCATION:Zoom\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        let occ = occurrences(&cal, OBJ, Auckland, &range("2026-12-01", "2026-12-08"));
        assert_eq!(occ.len(), 1);
        let o = &occ[0];
        let json = serde_json::to_value(o).unwrap();
        assert_eq!(json["title"], "Call, NY");
        // 15:00 New York (EST, UTC-5) = 20:00 UTC = 09:00 next day in Auckland (NZDT, UTC+13).
        assert_eq!(json["start"], "2026-12-02T09:00:00");
        assert_eq!(json["end"], "2026-12-02T10:00:00");
        assert_eq!(json["all_day"], false);
        assert_eq!(json["recurring"], false);
        assert_eq!(json["recurrence_id"], serde_json::Value::Null);
        assert_eq!(json["etag"], "\"e1\"");
        assert!(json.get("sort_key").is_none());
    }

    #[test]
    fn overrides_replace_and_cancel_instances() {
        let cal = parse_calendar(
            "BEGIN:VCALENDAR\n\
             BEGIN:VEVENT\nUID:s\nSUMMARY:Standup\nDTSTART;TZID=Pacific/Auckland:20261201T090000\nDTEND;TZID=Pacific/Auckland:20261201T091500\nRRULE:FREQ=DAILY;COUNT=5\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:s\nRECURRENCE-ID;TZID=Pacific/Auckland:20261202T090000\nSUMMARY:Standup (moved)\nDTSTART;TZID=Pacific/Auckland:20261202T110000\nDTEND;TZID=Pacific/Auckland:20261202T111500\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:s\nRECURRENCE-ID:20261202T200000Z\nSTATUS:CANCELLED\nDTSTART:20261202T200000Z\nEND:VEVENT\n\
             END:VCALENDAR\n",
        )
        .unwrap();
        let mut occ = occurrences(&cal, OBJ, Auckland, &range("2026-12-01", "2026-12-10"));
        occ.sort_by_key(|o| o.sort_key);
        let got: Vec<_> = occ
            .iter()
            .map(|o| {
                (
                    serde_json::to_value(o.start)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .to_owned(),
                    o.title.clone(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("2026-12-01T09:00:00".to_string(), "Standup".to_string()),
                (
                    "2026-12-02T11:00:00".to_string(),
                    "Standup (moved)".to_string()
                ),
                // 2026-12-03 09:00 NZDT is 2026-12-02T20:00Z: cancelled.
                ("2026-12-04T09:00:00".to_string(), "Standup".to_string()),
                ("2026-12-05T09:00:00".to_string(), "Standup".to_string()),
            ]
        );
        assert!(occ.iter().all(|o| o.recurring && o.recurrence_id.is_some()));
        assert_eq!(occ[1].recurrence_id.as_deref(), Some("20261201T200000Z"));
        let ids: HashSet<_> = occ.iter().map(|o| &o.id).collect();
        assert_eq!(ids.len(), occ.len(), "ids are unique");
    }

    #[test]
    fn out_of_range_is_skipped() {
        let cal = parse_calendar("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:u\nDTSTART;VALUE=DATE:20261130\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        assert!(occurrences(&cal, OBJ, Auckland, &range("2026-12-01", "2026-12-08")).is_empty());
        assert_eq!(
            occurrences(&cal, OBJ, Auckland, &range("2026-11-30", "2026-12-01")).len(),
            1
        );
    }
}
