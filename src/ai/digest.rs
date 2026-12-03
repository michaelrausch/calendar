//! Mochi's daily messages for the Signal bot: a good-morning note about the
//! day ahead and a good-night note about tomorrow.
//!
//! Claude writes a short note from the same facts as the Today briefing; the
//! agenda under it is listed here, from the calendar, so its times are exact.

use chrono::NaiveDate;

use crate::{
    api::read::{load_events, load_todos},
    error::AppError,
    events::Occurrence,
    model::Local,
    state::UserState,
    todos::Todo,
};

use super::{
    Ai,
    assistant::MOCHI,
    briefing::{bike_tomorrow, facts, gap_note, weather_facts, weather_line},
    naive, now_local,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Digest {
    /// About today, first thing in the morning.
    Morning,
    /// About tomorrow, in the evening.
    Night,
}

const MORNING: &str = "\
You're sending the user their good-morning message over Signal. You get the current time, today's schedule, \
tasks due and sometimes the weather. The full agenda is listed under your note, so don't list every event: \
write a warm one-line good morning, then 1 to 3 short sentences about what matters today.";

const NIGHT: &str = "\
You're sending the user their good-night message over Signal. You get the current time, tomorrow's schedule, \
tasks due tomorrow or still open, and sometimes the weather. Tomorrow's agenda is listed under your note, so \
don't list every event: write 1 to 3 short sentences about tomorrow, then a short, warm good night.";

const RULES: &str = "\
What to say, most important first:
- Anything that needs attention: overdue or high-priority tasks, payments or deadlines, events that clash, or \
no time to travel to an event somewhere else. These are marked in the schedule: only call something a \
clash when it is marked as one. An event marked free doesn't block time, so overlapping it is fine.
- Otherwise, how the day starts (the first event and its time) and any useful free stretch.
- One event right after another is normal: mention it at most in passing, never as a warning.
- Gaps are worked out for you: use them exactly as given and never calculate gaps or durations yourself.
- Weather: mention it only if it is given to you. If there is a line about biking to work tomorrow, add one \
short sentence about it.
- Only say what is there. Never mention things that are absent or fine (\"nothing is due\", \"no tasks\").
- If the day has no events, say it's a clear day, in one sentence.
Plain text only: no markdown, no asterisks, no headings, no lists, no emoji. Be specific with times (\"9:30 am\").";

impl Ai {
    /// The message to send: Mochi's note, then the agenda.
    pub(crate) async fn digest(&self, state: &UserState, which: Digest) -> Result<String, AppError> {
        let now = now_local(state.timezone);
        let today = now.date();
        let fmt = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
        let (start, end) = (fmt(today), fmt(today + chrono::Days::new(2)));
        let (events, todos) = tokio::try_join!(
            load_events(state, &start, &end, None),
            load_todos(state, None, false),
        )?;
        let weather = match state.location {
            Some(_) => state.weather.forecast().await.ok(),
            None => None,
        };

        let mut prompt = format!("Current time: {}.\n", now.format("%H:%M"));
        let (day, task) = match which {
            Digest::Morning => {
                prompt.push_str(&facts(now, &events, &todos));
                if let Some(w) = &weather {
                    for line in weather_facts(w, now).lines {
                        prompt.push_str(&line);
                        prompt.push('\n');
                    }
                }
                (today, MORNING)
            }
            Digest::Night => {
                let tomorrow = today.succ_opt().unwrap_or(today);
                prompt.push_str(&tomorrow_facts(today, &events, &todos));
                if let Some(w) = &weather {
                    // Written for the Today page, so it says "today".
                    if let Some(line) = weather_line(w, tomorrow) {
                        prompt.push_str(&line.replacen("Weather today", "Weather tomorrow", 1));
                        prompt.push('\n');
                    }
                    if let Some((_, line)) = bike_tomorrow(w, today) {
                        prompt.push_str(&line);
                        prompt.push('\n');
                    }
                }
                (tomorrow, NIGHT)
            }
        };

        let system = format!("{MOCHI}\n\n{task}\n\n{RULES}");
        let what = match which {
            Digest::Morning => "morning message",
            Digest::Night => "night message",
        };
        let note = self.claude.text(what, &system, prompt, "low").await?;
        Ok(format!("{}\n\n{}", note.trim(), agenda(which, day, &events, &todos)))
    }
}

/// Whether `o` takes place on `day` (cancelled ones don't).
fn on_day(o: &Occurrence, day: NaiveDate) -> bool {
    o.status.as_deref() != Some("CANCELLED")
        && naive(o.start).date() <= day
        && (naive(o.end).date() > day || (naive(o.end).date() == day && !o.all_day))
}

/// "09:00–10:00 Title (at Place)" or "all day: Title".
fn event_line(o: &Occurrence) -> String {
    let mut s = match (o.all_day, o.start, o.end) {
        (false, Local::DateTime(s), Local::DateTime(e)) => {
            format!("{}–{} {}", s.format("%H:%M"), e.format("%H:%M"), o.title)
        }
        _ => format!("all day: {}", o.title),
    };
    if let Some(loc) = o.location.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        s.push_str(&format!(" (at {loc})"));
    }
    s
}

/// Tasks due by the end of `day`, soonest first, with whether each is overdue on `today`.
fn due_by<'a>(todos: &'a [Todo], day: NaiveDate, today: NaiveDate) -> Vec<(&'a Todo, bool)> {
    let mut due: Vec<_> = todos
        .iter()
        .filter_map(|t| {
            let d = naive(t.due?).date();
            (d <= day).then_some((t, d < today))
        })
        .collect();
    due.sort_by_key(|(t, _)| t.due.map(naive));
    due.truncate(12);
    due
}

/// Tomorrow's schedule and tasks, for the night message.
fn tomorrow_facts(today: NaiveDate, events: &[Occurrence], todos: &[Todo]) -> String {
    let tomorrow = today.succ_opt().unwrap_or(today);
    let mut out = format!(
        "Today is {}. Tomorrow is {}.\n",
        today.format("%A %-d %B"),
        tomorrow.format("%A %-d %B %Y")
    );
    let day: Vec<&Occurrence> = events.iter().filter(|o| on_day(o, tomorrow)).collect();
    if day.is_empty() {
        out.push_str("No events tomorrow.\n");
    } else {
        out.push_str("Events tomorrow:\n");
        let timed: Vec<&Occurrence> = day.iter().copied().filter(|o| !o.all_day).collect();
        for o in &day {
            out.push_str(&format!("- {}", event_line(o)));
            if !o.busy {
                out.push_str(" (marked free)");
            }
            if !o.all_day
                && let Some(i) = timed.iter().position(|t| std::ptr::eq(*t, *o))
                && let Some(next) = timed.get(i + 1)
            {
                out.push_str(&gap_note(o, next));
            }
            out.push('\n');
        }
    }
    let due = due_by(todos, tomorrow, today);
    if !due.is_empty() {
        out.push_str("Tasks due by tomorrow:\n");
        for (t, overdue) in due {
            let d = naive(t.due.expect("filtered")).date();
            let when = if overdue {
                format!("overdue since {}", d.format("%a %-d %b"))
            } else if d == today {
                "due today, still open".into()
            } else {
                "due tomorrow".into()
            };
            let high = if t.priority.is_some_and(|p| p <= 4) { ", high priority" } else { "" };
            out.push_str(&format!("- {} ({when}{high})\n", t.title));
        }
    }
    out
}

/// The agenda under the note: the day's events, then tasks due.
fn agenda(which: Digest, day: NaiveDate, events: &[Occurrence], todos: &[Todo]) -> String {
    let heading = match which {
        Digest::Morning => format!("Today, {}", day.format("%a %-d %b")),
        Digest::Night => format!("Tomorrow, {}", day.format("%a %-d %b")),
    };
    let mut out = heading;
    let day_events: Vec<&Occurrence> = events.iter().filter(|o| on_day(o, day)).collect();
    if day_events.is_empty() {
        out.push_str("\nNothing on the calendar.");
    }
    for o in day_events {
        out.push_str(&format!("\n- {}", event_line(o)));
    }
    // In the morning, what's due today or overdue; at night, also what's due tomorrow.
    let today = match which {
        Digest::Morning => day,
        Digest::Night => day.pred_opt().unwrap_or(day),
    };
    let due = due_by(todos, day, today);
    if !due.is_empty() {
        out.push_str("\n\nDue");
        for (t, overdue) in due {
            let d = naive(t.due.expect("filtered"));
            let when = if overdue {
                "overdue".to_owned()
            } else {
                match t.due {
                    Some(Local::DateTime(dt)) if d.date() == day => dt.format("%H:%M").to_string(),
                    _ if d.date() < day => "today".into(),
                    _ => String::new(),
                }
            };
            let when = if when.is_empty() { String::new() } else { format!(" ({when})") };
            out.push_str(&format!("\n- {}{when}", t.title));
        }
    }
    out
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

    #[test]
    fn agenda_lists_the_day() {
        let mut gym = event("Gym", "2026-12-04T07:00", "2026-12-04T08:00");
        gym.location = Some("Anytime Fitness".into());
        let events = [
            event("Today thing", "2026-12-03T10:00", "2026-12-03T11:00"),
            event("Holiday", "2026-12-04", "2026-12-05"),
            gym,
            event("Standup", "2026-12-04T09:00", "2026-12-04T09:15"),
        ];
        let day = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        assert_eq!(
            agenda(Digest::Night, day, &events, &[]),
            "Tomorrow, Fri 4 Dec\n- all day: Holiday\n- 07:00–08:00 Gym (at Anytime Fitness)\n- 09:00–09:15 Standup"
        );
        let today = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let facts = tomorrow_facts(today, &events, &[]);
        assert!(facts.contains("- 07:00–08:00 Gym (at Anytime Fitness) — 1 h free before the next event\n"), "{facts}");
        assert!(!facts.contains("Today thing"), "{facts}");
        assert_eq!(
            agenda(Digest::Morning, today, &events, &[]),
            "Today, Thu 3 Dec\n- 10:00–11:00 Today thing"
        );
    }
}
