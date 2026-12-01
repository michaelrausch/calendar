//! Repeat rules in words, for the share page.

use chrono::NaiveDate;

use crate::ical::Component;

/// "Every week on Monday and Wednesday, until 3 March 2027" from the RRULE.
pub(super) fn describe_rule(cal: &Component) -> Option<String> {
    let master = cal.master("VEVENT")?;
    let rule = &master.prop("RRULE")?.value;
    let (mut freq, mut interval, mut days, mut count, mut until) = (None, 1u32, Vec::new(), None, None);
    for part in rule.split(';') {
        let Some((k, v)) = part.split_once('=') else { continue };
        match k.to_ascii_uppercase().as_str() {
            "FREQ" => freq = Some(v.to_ascii_uppercase()),
            "INTERVAL" => interval = v.parse().unwrap_or(1).max(1),
            "BYDAY" => days = v.split(',').filter_map(day_name).collect(),
            "COUNT" => count = v.parse::<u32>().ok(),
            "UNTIL" => until = v.get(..8).and_then(|d| NaiveDate::parse_from_str(d, "%Y%m%d").ok()),
            _ => {}
        }
    }
    let unit = match freq?.as_str() {
        "DAILY" => "day",
        "WEEKLY" => "week",
        "MONTHLY" => "month",
        "YEARLY" => "year",
        _ => return Some("Repeats".into()),
    };
    let mut s = if interval == 1 {
        format!("Every {unit}")
    } else {
        format!("Every {interval} {unit}s")
    };
    if unit == "week" && !days.is_empty() {
        s.push_str(" on ");
        s.push_str(&join_and(&days));
    }
    if let Some(u) = until {
        s.push_str(&format!(", until {}", u.format("%-d %B %Y")));
    } else if let Some(c) = count {
        s.push_str(&format!(", {c} times"));
    }
    Some(s)
}

fn day_name(code: &str) -> Option<&'static str> {
    let code = code.trim_start_matches(|c: char| c == '+' || c == '-' || c.is_ascii_digit());
    Some(match code.to_ascii_uppercase().as_str() {
        "MO" => "Monday",
        "TU" => "Tuesday",
        "WE" => "Wednesday",
        "TH" => "Thursday",
        "FR" => "Friday",
        "SA" => "Saturday",
        "SU" => "Sunday",
        _ => return None,
    })
}

fn join_and(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
