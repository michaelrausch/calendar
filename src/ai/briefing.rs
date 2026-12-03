//! `GET /api/ai/briefing`: a few sentences about the day for the Today view,
//! written from today's events, the tasks due and the weather.
//!
//! Briefings are cached (in memory) against what they were written from: the
//! part of the day, the day's events and tasks, and the weather in broad
//! strokes. Reloading the page doesn't call the API again; a change to the
//! day's events or tasks, a new part of the day, or a real change in the
//! weather writes a new one.

use std::hash::{DefaultHasher, Hash, Hasher};

use axum::Json;
use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use serde::Serialize;
use serde_json::Value;

use crate::{
    api::read::{load_events, load_todos},
    error::AppError,
    events::Occurrence,
    model::Local,
    state::UserState,
};

use super::{ai, naive, now_local};

const SYSTEM: &str = "\
You write the short briefing at the top of the user's calendar app's Today page. \
You get the current time, today's schedule (each event marked finished, happening now or upcoming), \
tasks due and the weather. Write 1 to 4 short sentences in the second person about what's left of the day.

What to say, most important first:
- Anything that needs attention: overdue or high-priority tasks, payments or deadlines due today, events that \
clash, or no time to travel to an event somewhere else. These are marked in the schedule: only call \
something a clash when it is marked as one. An event marked free doesn't block time, so overlapping it is fine.
- Otherwise, simply what's coming up and any useful free stretch.
- One event starting right after another is normal: say so at most in passing, never as a warning, and don't \
come back to it. State it plainly (\"Ben and the gym run back to back\") without reassurance: no \"which is \
fine\", \"that's okay\" or \"no problem\".
- Trust the markers: never describe an upcoming event as past. Gaps are worked out for you: use them exactly \
as given and never calculate gaps or durations yourself.
- Weather: mention it only if it is given to you (it is left out on ordinary days). Bad weather matters for \
something outdoors or for getting somewhere. If you're told it's a nice day, say so briefly. If UV is high, \
suggest sunscreen for going out. If there is a line about biking to work tomorrow, end with one short \
sentence about it.
- Only say what is there. Never mention things that are absent or fine (\"nothing is due\", \"no tasks\", \
\"the weather won't affect it\", \"dry\", \"no rush\", \"which is fine\"). Don't judge the schedule \
for the user: describe it.

Highlight the one to three most important phrases by wrapping them in **double asterisks** (e.g. \
\"**Rent is overdue**\", \"**back to back at 2:30 pm**\"); nothing else. Be specific with times (\"2:30 pm\"). \
No greeting (the page already greets the user), no headings, no lists, no other markdown, no emoji. \
If nothing is left today, say so in one short sentence and mention the first thing tomorrow.";

#[derive(Serialize)]
pub struct Briefing {
    text: String,
}

pub async fn briefing(state: UserState) -> Result<Json<Briefing>, AppError> {
    let ai = ai(&state)?;
    let now = now_local(state.timezone);
    let today = now.date();
    let fmt = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    let day_after = today + chrono::Days::new(2);

    let (start, end) = (fmt(today), fmt(day_after));
    let (events, todos) = tokio::try_join!(
        load_events(&state, &start, &end, None),
        load_todos(&state, None, false),
    )?;
    let weather = match state.location {
        Some(_) => state.weather.forecast().await.ok(),
        None => None,
    };

    // The exact time goes only into the prompt: the cache key below changes when
    // an event starts or ends (its marker), not every minute.
    let schedule = format!(
        "It is {}.\n{}",
        part_of_day(now),
        facts(now, &events, &todos)
    );
    let weather = weather
        .as_ref()
        .map(|w| weather_facts(w, now))
        .unwrap_or_default();
    // The forecast is refetched every ten minutes and its numbers drift, so
    // only the verdicts (nice day, high UV, bike tomorrow…) count as a change.
    let key = {
        let mut h = DefaultHasher::new();
        // Whose briefing it is, so one person's is never served to another.
        state.user_id.hash(&mut h);
        schedule.hash(&mut h);
        weather.signature.hash(&mut h);
        h.finish()
    };

    // Held across the call so a burst of reloads shares one request.
    let mut cache = ai.briefing.lock().await;
    if let Some((_, text)) = cache.iter().find(|(k, _)| *k == key) {
        tracing::debug!("briefing served from the cache");
        return Ok(Json(Briefing { text: text.clone() }));
    }
    let mut prompt = format!("Current time: {}.\n{schedule}", now.format("%H:%M"));
    for line in &weather.lines {
        prompt.push_str(line);
        prompt.push('\n');
    }
    let text = ai.claude.text("briefing", SYSTEM, prompt, "low").await?;
    tracing::info!("briefing written");
    // A few recent ones, so undoing a change (ticking a task off, then Undo)
    // brings back the earlier briefing without a new call.
    cache.insert(0, (key, text.clone()));
    cache.truncate(BRIEFINGS_KEPT);
    Ok(Json(Briefing { text }))
}

const BRIEFINGS_KEPT: usize = 8;

/// Coarse, so the cached briefing lasts a few hours at most.
fn part_of_day(now: NaiveDateTime) -> &'static str {
    match now.hour() {
        0..=11 => "morning",
        12..=16 => "afternoon",
        _ => "evening",
    }
}

fn time(l: Local) -> String {
    match l {
        Local::Date(_) => "all day".into(),
        Local::DateTime(dt) => dt.format("%H:%M").to_string(),
    }
}

/// The day's schedule and tasks, as plain text (the weather is added separately).
/// Today's timed events are marked as finished, happening now or upcoming, so
/// the model doesn't have to work that out from the clock.
pub(super) fn facts(now: NaiveDateTime, events: &[Occurrence], todos: &[crate::todos::Todo]) -> String {
    let today = now.date();
    let mut out = format!("Today is {}.\n", today.format("%A %-d %B %Y"));
    let tomorrow = today.succ_opt().unwrap_or(today);
    let on = |o: &&Occurrence, day: NaiveDate| {
        o.status.as_deref() != Some("CANCELLED")
            && naive(o.start).date() <= day
            && (naive(o.end).date() > day || (naive(o.end).date() == day && !o.all_day))
    };
    let line = |o: &Occurrence| {
        let mut s = if o.all_day {
            format!("- all day: {}", o.title)
        } else {
            format!("- {}–{} {}", time(o.start), time(o.end), o.title)
        };
        if let Some(loc) = o.location.as_deref().filter(|l| !l.is_empty()) {
            s.push_str(&format!(" (at {loc})"));
        }
        if !o.busy {
            s.push_str(" (marked free)");
        }
        s
    };

    let state = |o: &Occurrence| {
        if o.all_day {
            ""
        } else if naive(o.end) <= now {
            " [finished]"
        } else if naive(o.start) <= now {
            " [happening now]"
        } else {
            " [upcoming]"
        }
    };

    let today_events: Vec<_> = events.iter().filter(|o| on(o, today)).collect();
    if today_events.is_empty() {
        out.push_str("No events today.\n");
    } else {
        out.push_str("Events today:\n");
        let timed: Vec<&&Occurrence> = today_events.iter().filter(|o| !o.all_day).collect();
        for o in &today_events {
            out.push_str(&line(o));
            out.push_str(state(o));
            // The gap to the next timed event, worked out here: models get
            // this arithmetic wrong.
            if !o.all_day
                && let Some(i) = timed.iter().position(|t| std::ptr::eq(**t, *o))
                && let Some(next) = timed.get(i + 1)
            {
                out.push_str(&gap_note(o, next));
            }
            out.push('\n');
        }
    }
    let tomorrow_events: Vec<_> = events.iter().filter(|o| on(o, tomorrow)).take(4).collect();
    if !tomorrow_events.is_empty() {
        out.push_str("Tomorrow starts with:\n");
        for o in tomorrow_events {
            out.push_str(&line(o));
            out.push('\n');
        }
    }

    let due: Vec<_> = todos
        .iter()
        .filter(|t| t.due.is_some_and(|d| naive(d).date() <= today))
        .take(12)
        .collect();
    if !due.is_empty() {
        out.push_str("Tasks due today or overdue:\n");
        for t in due {
            let d = t.due.expect("filtered");
            let when = if naive(d).date() < today {
                format!("overdue since {}", naive(d).format("%a %-d %b"))
            } else {
                match d {
                    Local::Date(_) => "due today".into(),
                    Local::DateTime(dt) => format!("due today at {}", dt.format("%H:%M")),
                }
            };
            let high = if t.priority.is_some_and(|p| p <= 4) { ", high priority" } else { "" };
            out.push_str(&format!("- {} ({when}{high})\n", t.title));
        }
    }
    out
}

/// The gap to the next event, worded neutrally: events that follow each other
/// are normal. Only an overlap, or no time to get to a different place, is
/// worded as a problem, and only between two busy events: one marked free
/// doesn't block time, so overlapping it is fine.
pub(super) fn gap_note(this: &Occurrence, next: &Occurrence) -> String {
    let minutes = (naive(next.start) - naive(this.end)).num_minutes();
    if !this.busy || !next.busy {
        return if minutes < 0 {
            " — runs alongside the next event (one is marked free, so not a clash)".into()
        } else if minutes == 0 {
            " — the next event starts right after".into()
        } else {
            format!(" — {} free before the next event", duration_text(minutes))
        };
    }
    let place = |o: &Occurrence| {
        o.location
            .as_deref()
            .map(|l| l.trim().to_lowercase())
            .filter(|l| !l.is_empty())
    };
    let elsewhere = matches!((place(this), place(next)), (Some(a), Some(b)) if a != b);
    if minutes < 0 {
        " — overlaps the next event (a clash)".into()
    } else if minutes == 0 && elsewhere {
        " — the next event starts right after, somewhere else (no time to travel)".into()
    } else if minutes == 0 {
        " — the next event starts right after".into()
    } else {
        format!(" — {} free before the next event", duration_text(minutes))
    }
}

/// "45 min", "1 h", "2 h 15 min".
pub(crate) fn duration_text(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Today's index in the daily forecast, if the weather is worth mentioning at
/// all: rain likely, storms, snow, heavy rain, heat or a frost. On an ordinary
/// day the briefing isn't told the weather, so it can't pad with it.
fn notable_day(w: &Value, today: NaiveDate) -> Option<usize> {
    let date = today.format("%Y-%m-%d").to_string();
    let daily = &w["daily"];
    let i = daily["time"].as_array()?.iter().position(|t| t == &date)?;
    let code = daily["weather_code"][i].as_i64().unwrap_or(-1);
    let rain = daily["precipitation_probability_max"][i].as_i64().unwrap_or(0);
    let hi = daily["temperature_2m_max"][i].as_f64().unwrap_or(20.0);
    let lo = daily["temperature_2m_min"][i].as_f64().unwrap_or(10.0);
    let rough = matches!(code, 65 | 67 | 71..=77 | 82 | 85 | 86 | 95..=99);
    (rain >= 50 || rough || hi >= 28.0 || lo <= 1.0).then_some(i)
}

/// What the briefing is told about the weather, already judged: bad weather,
/// a nice day, high UV, and (in the evening before a workday) whether
/// tomorrow suits biking to work. An ordinary day gives no lines at all.
#[derive(Default, Debug, PartialEq)]
pub(super) struct WeatherFacts {
    pub(super) lines: Vec<String>,
    /// The verdicts alone, for the cache key (the numbers drift).
    signature: String,
}

/// UV index from which sunscreen is worth a mention ("high" on the WHO scale).
const HIGH_UV: f64 = 6.0;

pub(super) fn weather_facts(w: &Value, now: NaiveDateTime) -> WeatherFacts {
    let mut out = WeatherFacts::default();
    let today = now.date();
    let daily = &w["daily"];
    let Some(days) = daily["time"].as_array() else {
        return out;
    };
    let index = |d: NaiveDate| {
        let s = d.format("%Y-%m-%d").to_string();
        days.iter().position(|t| t == &s)
    };
    let num = |key: &str, i: usize| daily[key][i].as_f64();

    if let Some(i) = index(today) {
        let code = daily["weather_code"][i].as_i64().unwrap_or(-1);
        let rain = num("precipitation_probability_max", i).unwrap_or(0.0);
        let hi = num("temperature_2m_max", i).unwrap_or(0.0);
        if let Some(line) = weather_line(w, today) {
            out.signature.push_str(&format!("bad:{}:{};", wmo_text(code), (rain as i64 / 35).min(2)));
            out.lines.push(line);
        } else if code <= 2 && rain <= 20.0 && (16.0..28.0).contains(&hi) && now.hour() < 18 {
            out.signature.push_str("nice;");
            out.lines.push(format!(
                "Today is a nice day: {}, up to {hi:.0}°C, little chance of rain. Say so.",
                wmo_text(code)
            ));
        }
        // Sunscreen only matters while the sun is still high.
        if let Some(uv) = num("uv_index_max", i).filter(|uv| *uv >= HIGH_UV)
            && now.hour() < 16
        {
            out.signature.push_str("uv;");
            out.lines.push(format!(
                "UV is high today (index {uv:.0}): suggest sunscreen when going outside."
            ));
        }
    }

    // In the evening before a workday: can the user bike to work tomorrow?
    if now.hour() >= 17
        && let Some((signature, line)) = bike_tomorrow(w, today)
    {
        out.signature.push_str(signature);
        out.lines.push(line);
    }
    out
}

/// Whether the day after `today` suits biking to work, if it's a workday in
/// the forecast: `(signature, line for the prompt)`.
pub(super) fn bike_tomorrow(w: &Value, today: NaiveDate) -> Option<(&'static str, String)> {
    let tomorrow = today.succ_opt()?;
    if tomorrow.weekday().num_days_from_monday() >= 5 {
        return None;
    }
    let daily = &w["daily"];
    let s = tomorrow.format("%Y-%m-%d").to_string();
    let j = daily["time"].as_array()?.iter().position(|t| t == &s)?;
    let num = |key: &str| daily[key][j].as_f64();
    let code = daily["weather_code"][j].as_i64().unwrap_or(-1);
    let rain = num("precipitation_probability_max").unwrap_or(100.0);
    let hi = num("temperature_2m_max").unwrap_or(0.0);
    let wind = num("wind_speed_10m_max").unwrap_or(99.0);
    let morning = hourly_at(w, tomorrow, 8).unwrap_or(hi - 5.0);
    let mut against = Vec::new();
    if rain > 20.0 || matches!(code, 51..=67 | 80..=82 | 95..=99) {
        against.push(format!("{rain:.0}% chance of rain"));
    }
    if wind > 20.0 {
        against.push(format!("wind up to {wind:.0} km/h"));
    }
    if hi < 16.0 || morning < 10.0 {
        against.push(format!("only {morning:.0}°C at 8 am, up to {hi:.0}°C"));
    }
    Some(if against.is_empty() {
        (
            "bike:yes;",
            format!(
                "Biking to work tomorrow looks good: {morning:.0}°C at 8 am, up to {hi:.0}°C, \
{rain:.0}% chance of rain, wind up to {wind:.0} km/h. End with one short sentence saying so."
            ),
        )
    } else {
        (
            "bike:no;",
            format!(
                "Biking to work tomorrow doesn't look good: {}. End with one short sentence saying so.",
                against.join(", ")
            ),
        )
    })
}

/// The hourly temperature on `day` at `hour`:00.
fn hourly_at(w: &Value, day: NaiveDate, hour: u32) -> Option<f64> {
    let at = format!("{}T{hour:02}:00", day.format("%Y-%m-%d"));
    let hourly = &w["hourly"];
    let k = hourly["time"].as_array()?.iter().position(|t| t == &at)?;
    hourly["temperature_2m"][k].as_f64()
}

/// "Weather today: rain, 12–17°C, up to 80% chance of rain; rain likely 15:00–19:00.",
/// or `None` on an ordinary day.
pub(super) fn weather_line(w: &Value, today: NaiveDate) -> Option<String> {
    let date = today.format("%Y-%m-%d").to_string();
    let daily = &w["daily"];
    let i = notable_day(w, today)?;
    let code = daily["weather_code"][i].as_i64().unwrap_or(-1);
    let mut s = format!(
        "Weather today: {}, {:.0}–{:.0}°C",
        wmo_text(code),
        daily["temperature_2m_min"][i].as_f64()?,
        daily["temperature_2m_max"][i].as_f64()?,
    );
    if let Some(p) = daily["precipitation_probability_max"][i].as_i64() {
        s.push_str(&format!(", up to {p}% chance of rain"));
    }
    // Hours today when rain is likely.
    let hourly = &w["hourly"];
    let wet: Vec<String> = hourly["time"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, t)| t.as_str().is_some_and(|t| t.starts_with(&date)))
        .filter(|(k, _)| hourly["precipitation_probability"][*k].as_i64().is_some_and(|p| p >= 50))
        .filter_map(|(_, t)| t.as_str().map(|t| t[11..16].to_owned()))
        .collect();
    if let (Some(first), Some(last)) = (wet.first(), wet.last()) {
        s.push_str(&format!("; rain likely between {first} and {last}"));
    }
    s.push('.');
    Some(s)
}

/// WMO weather interpretation codes, as Open-Meteo reports them.
fn wmo_text(code: i64) -> &'static str {
    match code {
        0 => "clear",
        1 => "mostly clear",
        2 => "partly cloudy",
        3 => "overcast",
        45 | 48 => "fog",
        51..=57 => "drizzle",
        61..=67 => "rain",
        71..=77 => "snow",
        80..=82 => "showers",
        85 | 86 => "snow showers",
        95..=99 => "thunderstorms",
        _ => "mixed weather",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
            all_day: false,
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
    fn marks_events_against_the_clock() {
        let events = [
            event("Standup", "2026-12-02T09:00", "2026-12-02T09:15"),
            event("Lunch", "2026-12-02T11:45", "2026-12-02T12:30"),
            event("Gym", "2026-12-02T12:30", "2026-12-02T13:30"),
        ];
        let now = NaiveDateTime::parse_from_str("2026-12-02T12:04", "%Y-%m-%dT%H:%M").unwrap();
        let text = facts(now, &events, &[]);
        assert!(text.contains("- 09:00–09:15 Standup [finished] — 2 h 30 min free before the next event"), "{text}");
        assert!(text.contains("- 11:45–12:30 Lunch [happening now] — the next event starts right after\n"), "{text}");
        assert!(text.contains("- 12:30–13:30 Gym [upcoming]\n"), "{text}");
    }

    #[test]
    fn only_travel_or_clashes_sound_like_problems() {
        let mut meeting = event("Meeting", "2026-12-02T14:00", "2026-12-02T14:30");
        let mut gym = event("Gym", "2026-12-02T14:30", "2026-12-02T15:30");
        assert_eq!(gap_note(&meeting, &gym), " — the next event starts right after");
        gym.location = Some("Anytime Fitness Ferrymead".into());
        assert_eq!(gap_note(&meeting, &gym), " — the next event starts right after");
        meeting.location = Some("Office".into());
        assert!(gap_note(&meeting, &gym).contains("no time to travel"));
        gym.start = Local::parse("2026-12-02T14:15").unwrap();
        assert!(gap_note(&meeting, &gym).contains("(a clash)"));
        // An event marked free never clashes, nor needs travel time.
        gym.busy = false;
        assert!(gap_note(&meeting, &gym).contains("not a clash"));
        gym.start = Local::parse("2026-12-02T14:30").unwrap();
        assert_eq!(gap_note(&meeting, &gym), " — the next event starts right after");
    }

    #[test]
    fn ordinary_weather_is_left_out() {
        let day = |code: i64, rain: i64, lo: f64, hi: f64| {
            json!({ "daily": {
                "time": ["2026-12-02"], "weather_code": [code],
                "temperature_2m_min": [lo], "temperature_2m_max": [hi],
                "precipitation_probability_max": [rain]
            }, "hourly": { "time": [], "precipitation_probability": [] } })
        };
        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let noon = today.and_hms_opt(12, 0, 0).unwrap();
        // Mild and overcast with a small chance of rain: nothing to say.
        assert_eq!(weather_line(&day(3, 20, 12.0, 18.0), today), None);
        assert_eq!(weather_facts(&day(3, 20, 12.0, 18.0), noon), WeatherFacts::default());
        assert!(weather_line(&day(61, 70, 12.0, 18.0), today).is_some());
        assert!(weather_line(&day(95, 30, 12.0, 18.0), today).is_some());
        assert!(weather_line(&day(0, 0, 15.0, 31.0), today).is_some());
        assert!(weather_line(&day(0, 0, -2.0, 9.0), today).is_some());
    }

    /// Wednesday 2 December (Thursday is a workday) and Thursday 3 December.
    fn two_days(tomorrow: (i64, f64, f64, f64), morning: f64) -> Value {
        let (code, rain, hi, wind) = tomorrow;
        json!({
            "daily": {
                "time": ["2026-12-02", "2026-12-03"],
                "weather_code": [1, code],
                "temperature_2m_min": [12.0, 11.0],
                "temperature_2m_max": [23.0, hi],
                "precipitation_probability_max": [5.0, rain],
                "uv_index_max": [8.4, 7.0],
                "wind_speed_10m_max": [12.0, wind]
            },
            "hourly": {
                "time": ["2026-12-03T08:00"],
                "temperature_2m": [morning],
                "precipitation_probability": [0]
            }
        })
    }

    #[test]
    fn nice_days_high_uv_and_biking_tomorrow() {
        let at = |h| NaiveDate::from_ymd_opt(2026, 12, 2).unwrap().and_hms_opt(h, 0, 0).unwrap();
        let good = two_days((1, 10.0, 21.0, 14.0), 13.0);

        let midday = weather_facts(&good, at(12));
        assert_eq!(midday.signature, "nice;uv;");
        assert!(midday.lines[0].starts_with("Today is a nice day: mostly clear, up to 23°C"), "{:?}", midday.lines);
        assert!(midday.lines[1].contains("UV is high today (index 8)"), "{:?}", midday.lines);

        // In the evening: no sunscreen, but a verdict on biking tomorrow.
        let evening = weather_facts(&good, at(19));
        assert_eq!(evening.signature, "bike:yes;");
        assert!(evening.lines[0].starts_with("Biking to work tomorrow looks good: 13°C at 8 am"), "{:?}", evening.lines);

        let wet_and_windy = weather_facts(&two_days((61, 70.0, 21.0, 35.0), 13.0), at(19));
        assert_eq!(wet_and_windy.signature, "bike:no;");
        assert!(wet_and_windy.lines[0].contains("70% chance of rain, wind up to 35 km/h"), "{:?}", wet_and_windy.lines);

        let cold = weather_facts(&two_days((1, 0.0, 14.0, 5.0), 6.0), at(19));
        assert!(cold.lines[0].contains("only 6°C at 8 am, up to 14°C"), "{:?}", cold.lines);

        // Friday evening: Saturday isn't a workday.
        let friday = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap().and_hms_opt(19, 0, 0).unwrap();
        assert!(weather_facts(&good, friday).lines.is_empty());
    }

    #[test]
    fn weather_summary() {
        let w = json!({
            "daily": {
                "time": ["2026-12-02", "2026-12-03"],
                "weather_code": [61, 0],
                "temperature_2m_min": [12.2, 10.0],
                "temperature_2m_max": [17.4, 20.0],
                "precipitation_probability_max": [80, 0]
            },
            "hourly": {
                "time": ["2026-12-02T14:00", "2026-12-02T15:00", "2026-12-02T16:00", "2026-12-03T15:00"],
                "precipitation_probability": [20, 60, 70, 90]
            }
        });
        let day = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        assert_eq!(
            weather_line(&w, day).unwrap(),
            "Weather today: rain, 12–17°C, up to 80% chance of rain; rain likely between 15:00 and 16:00."
        );
    }
}
