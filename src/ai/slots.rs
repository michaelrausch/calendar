//! Finding free time between events (wall-clock, in the configured zone).

use chrono::{NaiveDateTime, NaiveTime, TimeDelta};
use serde::Serialize;

use crate::events::Occurrence;

use super::naive;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Slot {
    #[serde(serialize_with = "minutes")]
    pub start: NaiveDateTime,
    #[serde(serialize_with = "minutes")]
    pub end: NaiveDateTime,
}

fn minutes<S: serde::Serializer>(t: &NaiveDateTime, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(&t.format("%Y-%m-%dT%H:%M"))
}

/// The times that count as busy: timed events that aren't cancelled and aren't
/// marked free. All-day events (birthdays, holidays, trips) don't block the clock.
pub fn busy(events: &[Occurrence]) -> Vec<(NaiveDateTime, NaiveDateTime)> {
    events
        .iter()
        .filter(|o| !o.all_day && o.busy && o.status.as_deref() != Some("CANCELLED"))
        .map(|o| (naive(o.start), naive(o.end)))
        .collect()
}

/// Gaps of at least `min` between `from` and `to`, only between `earliest` and
/// `latest` on each day, around the busy intervals (which may overlap).
pub fn free_slots(
    busy: &[(NaiveDateTime, NaiveDateTime)],
    from: NaiveDateTime,
    to: NaiveDateTime,
    earliest: NaiveTime,
    latest: NaiveTime,
    min: TimeDelta,
) -> Vec<Slot> {
    let mut busy: Vec<_> = busy.iter().copied().filter(|(s, e)| e > s).collect();
    busy.sort();

    let mut out = Vec::new();
    let mut day = from.date();
    while day <= to.date() {
        let open = day.and_time(earliest).max(from);
        let close = day.and_time(latest).min(to);
        let mut cursor = open;
        for &(s, e) in &busy {
            if e <= cursor || s >= close {
                continue;
            }
            if s > cursor && s - cursor >= min {
                out.push(Slot { start: cursor, end: s });
            }
            cursor = cursor.max(e);
            if cursor >= close {
                break;
            }
        }
        if close > cursor && close - cursor >= min {
            out.push(Slot {
                start: cursor,
                end: close,
            });
        }
        let Some(next) = day.succ_opt() else { break };
        day = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap()
    }
    fn hm(s: &str) -> NaiveTime {
        NaiveTime::parse_from_str(s, "%H:%M").unwrap()
    }

    #[test]
    fn gaps_between_events_within_working_hours() {
        let busy = [
            (t("2026-12-03T09:00"), t("2026-12-03T10:00")),
            // Overlaps the next one.
            (t("2026-12-03T12:00"), t("2026-12-03T13:30")),
            (t("2026-12-03T13:00"), t("2026-12-03T14:00")),
            (t("2026-12-03T16:30"), t("2026-12-03T19:00")),
        ];
        let slots = free_slots(
            &busy,
            t("2026-12-03T00:00"),
            t("2026-12-04T23:59"),
            hm("08:00"),
            hm("18:00"),
            TimeDelta::minutes(60),
        );
        let got: Vec<_> = slots
            .iter()
            .map(|s| format!("{}–{}", s.start.format("%d %H:%M"), s.end.format("%H:%M")))
            .collect();
        assert_eq!(
            got,
            [
                "03 08:00–09:00",
                "03 10:00–12:00",
                "03 14:00–16:30",
                "04 08:00–18:00"
            ]
        );
    }

    #[test]
    fn respects_the_window_and_minimum() {
        let busy = [(t("2026-12-03T10:00"), t("2026-12-03T10:45"))];
        let slots = free_slots(
            &busy,
            t("2026-12-03T09:30"),
            t("2026-12-03T11:30"),
            hm("08:00"),
            hm("18:00"),
            TimeDelta::minutes(45),
        );
        assert_eq!(
            slots,
            [Slot {
                start: t("2026-12-03T10:45"),
                end: t("2026-12-03T11:30")
            }]
        );
    }
}
