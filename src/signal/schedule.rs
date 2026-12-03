//! What the bot sends unasked, checked once a minute: Mochi's good-morning
//! message about the day, its good-night message about tomorrow, and a
//! reminder shortly before each timed event.
//!
//! Nothing is stored: after a restart, a daily message whose time has already
//! passed today isn't sent, and an event about to start may be reminded of again.

use std::{collections::HashMap, time::Duration};

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};

use crate::{ai::Digest, api::read::load_events, events::Occurrence, model::Local, state::{AppState, UserState}};

use super::Outbox;

/// How long after its time a daily message is still sent (retried each minute if it fails).
const LATE: TimeDelta = TimeDelta::minutes(30);

pub(super) struct Plan {
    pub morning: Option<NaiveTime>,
    pub night: Option<NaiveTime>,
    pub remind_minutes: Option<u32>,
}

struct Daily {
    which: Digest,
    at: NaiveTime,
    /// The last day it was sent (or skipped).
    last: Option<NaiveDate>,
}

pub(super) async fn run(state: AppState, outbox: Outbox, plan: Plan) {
    let tz = match state.owner_state().await {
        Ok(owner) => owner.timezone,
        Err(_) => state.default_timezone,
    };
    let now = local_now(tz);
    let mut daily: Vec<Daily> = [(Digest::Morning, plan.morning), (Digest::Night, plan.night)]
        .into_iter()
        .filter_map(|(which, at)| {
            let at = at?;
            // Started after today's time: it has gone out already, or is late.
            let last = (now.time() >= at).then_some(now.date());
            Some(Daily { which, at, last })
        })
        .collect();
    // Events reminded of, by occurrence and start, until they start.
    let mut reminded: HashMap<String, NaiveDateTime> = HashMap::new();
    tracing::info!(
        morning = ?plan.morning,
        night = ?plan.night,
        remind_minutes = ?plan.remind_minutes,
        "Signal schedule on"
    );

    loop {
        sleep_to_next_minute().await;
        // Everything is the owner's; wait quietly until they have an account.
        let owner = match state.owner_state().await {
            Ok(o) => o,
            Err(e) => {
                tracing::debug!(error = %e, "Signal schedule waiting for the owner's calendar account");
                continue;
            }
        };
        let now = local_now(owner.timezone);
        if let Some(minutes) = plan.remind_minutes {
            remind(&owner, &outbox, now, minutes, &mut reminded).await;
        }
        for d in &mut daily {
            let at = now.date().and_time(d.at);
            if d.last == Some(now.date()) || now < at || now >= at + LATE {
                continue;
            }
            if send_digest(&owner, &outbox, d.which).await {
                d.last = Some(now.date());
            }
        }
    }
}

/// Whether it was sent.
async fn send_digest(state: &UserState, outbox: &Outbox, which: Digest) -> bool {
    let Some(ai) = state.ai.as_ref() else {
        return false;
    };
    let text = match ai.digest(state, which).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %e, ?which, "could not write the daily Signal message; retrying next minute");
            return false;
        }
    };
    match outbox.send(&text).await {
        Ok(()) => {
            tracing::info!(?which, "daily Signal message sent");
            true
        }
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), ?which, "could not send the daily Signal message");
            false
        }
    }
}

/// Remind of timed events starting within `minutes`, each once.
async fn remind(
    state: &UserState,
    outbox: &Outbox,
    now: NaiveDateTime,
    minutes: u32,
    reminded: &mut HashMap<String, NaiveDateTime>,
) {
    reminded.retain(|_, start| *start > now);
    let until = now + TimeDelta::minutes(i64::from(minutes));
    let fmt = |t: NaiveDateTime| t.format("%Y-%m-%dT%H:%M").to_string();
    let events = match load_events(state, &fmt(now), &fmt(until + TimeDelta::minutes(1)), None).await {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(error = %e, "could not check for events to remind of");
            return;
        }
    };
    let soon: Vec<(&Occurrence, String)> = starting_soon(&events, now, until)
        .into_iter()
        .map(|o| (o, key(o)))
        .filter(|(_, k)| !reminded.contains_key(k))
        .collect();
    if soon.is_empty() {
        return;
    }
    let text = reminder(now, &soon.iter().map(|(o, _)| *o).collect::<Vec<_>>());
    match outbox.send(&text).await {
        Ok(()) => {
            tracing::info!(events = soon.len(), "Signal reminder sent");
            for (o, k) in soon {
                if let Local::DateTime(start) = o.start {
                    reminded.insert(k, start);
                }
            }
        }
        Err(e) => tracing::warn!(error = format!("{e:#}"), "could not send a Signal reminder"),
    }
}

fn key(o: &Occurrence) -> String {
    format!("{}@{:?}", o.id, o.start)
}

/// Timed, not cancelled, starting after `now` and by `until`; soonest first.
fn starting_soon(events: &[Occurrence], now: NaiveDateTime, until: NaiveDateTime) -> Vec<&Occurrence> {
    let mut soon: Vec<&Occurrence> = events
        .iter()
        .filter(|o| !o.all_day && o.status.as_deref() != Some("CANCELLED"))
        .filter(|o| matches!(o.start, Local::DateTime(s) if s > now && s <= until))
        .collect();
    soon.sort_by_key(|o| match o.start {
        Local::DateTime(s) => s,
        Local::Date(d) => d.and_time(NaiveTime::MIN),
    });
    soon
}

/// "Dentist starts in 15 min (10:30, at Smile Dental).", a line per event.
fn reminder(now: NaiveDateTime, events: &[&Occurrence]) -> String {
    events
        .iter()
        .filter_map(|o| {
            let Local::DateTime(start) = o.start else { return None };
            // Rounded up: the check runs just after the minute.
            let left = start - now;
            let mins = left.num_minutes() + i64::from(left.num_seconds() % 60 > 0);
            let place = o
                .location
                .as_deref()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(|l| format!(", at {l}"))
                .unwrap_or_default();
            Some(format!("{} starts in {mins} min ({}{place}).", o.title, start.format("%H:%M")))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn local_now(tz: chrono_tz::Tz) -> NaiveDateTime {
    Utc::now().with_timezone(&tz).naive_local()
}

/// Sleep until just after the next minute starts.
async fn sleep_to_next_minute() {
    let now = Utc::now();
    let into = (now.timestamp().rem_euclid(60) as u64) * 1000 + u64::from(now.timestamp_subsec_millis());
    tokio::time::sleep(Duration::from_millis(60_000 - into.min(59_999) + 500)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(title: &str, start: &str, end: &str) -> Occurrence {
        let p = |s| Local::parse(s).unwrap();
        Occurrence {
            id: title.into(),
            calendar: "home".into(),
            resource: format!("{title}.ics"),
            uid: title.into(),
            recurrence_id: None,
            title: title.into(),
            location: None,
            description: None,
            start: p(start),
            end: p(end),
            all_day: !start.contains('T'),
            recurring: false,
            repeat: None,
            busy: true,
            status: None,
            etag: None,
            share_url: None,
            sort_key: chrono::Utc::now().with_timezone(&chrono_tz::UTC),
        }
    }

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").unwrap()
    }

    #[test]
    fn picks_timed_events_starting_soon() {
        let mut cancelled = event("Cancelled", "2026-12-03T10:20", "2026-12-03T10:30");
        cancelled.status = Some("CANCELLED".into());
        let events = [
            event("Ongoing", "2026-12-03T10:00", "2026-12-03T11:00"),
            event("All day", "2026-12-03", "2026-12-04"),
            cancelled,
            event("Dentist", "2026-12-03T10:30", "2026-12-03T11:00"),
            event("Later", "2026-12-03T10:31", "2026-12-03T11:00"),
            event("Coffee", "2026-12-03T10:20", "2026-12-03T10:40"),
        ];
        let now = at("2026-12-03T10:15:00");
        let soon = starting_soon(&events, now, now + TimeDelta::minutes(15));
        let titles: Vec<&str> = soon.iter().map(|o| o.title.as_str()).collect();
        assert_eq!(titles, ["Coffee", "Dentist"]);
    }

    #[test]
    fn reminder_text() {
        let mut dentist = event("Dentist", "2026-12-03T10:30", "2026-12-03T11:00");
        dentist.location = Some("Smile Dental".into());
        let coffee = event("Coffee", "2026-12-03T10:16", "2026-12-03T10:40");
        assert_eq!(
            reminder(at("2026-12-03T10:15:00"), &[&coffee, &dentist]),
            "Coffee starts in 1 min (10:16).\nDentist starts in 15 min (10:30, at Smile Dental)."
        );
        // Just after the minute: still "in 15 min".
        assert_eq!(
            reminder(at("2026-12-03T10:15:01"), &[&dentist]),
            "Dentist starts in 15 min (10:30, at Smile Dental)."
        );
    }
}
