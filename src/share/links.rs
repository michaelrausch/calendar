//! "Add to Google / Outlook" links for the share page.

use chrono::Utc;
use chrono_tz::Tz;
use url::Url;

use crate::{
    events::Occurrence,
    ical::{
        Component,
        time::{TzResolver, format_utc},
    },
    model::Local,
    recurrence::Span,
};

/// A date as `YYYYMMDD`, a time as the UTC instant.
fn google_stamp(l: Local, tz: Tz) -> String {
    match l {
        Local::Date(d) => d.format("%Y%m%d").to_string(),
        Local::DateTime(_) => format_utc(l.instant(tz)),
    }
}

/// Google Calendar's "add event" link. A repeating event links the whole series
/// from its first occurrence.
pub(super) fn google_link(cal: &Component, o: &Occurrence, tz: Tz) -> String {
    let mut dates = format!("{}/{}", google_stamp(o.start, tz), google_stamp(o.end, tz));
    let mut params: Vec<(&str, String)> = vec![("action", "TEMPLATE".into()), ("text", o.title.clone())];
    if o.recurring {
        let resolver = TzResolver::new(tz, cal);
        let master = cal.master("VEVENT");
        if let Some((m, span)) = master.and_then(|m| Some((m, Span::of(m, "DTEND", &resolver)?))) {
            dates = format!(
                "{}/{}",
                google_stamp(Local::from_when(span.start, tz), tz),
                google_stamp(Local::from_when(span.end, tz), tz)
            );
            let rules: Vec<String> = m.props("RRULE").map(|p| format!("RRULE:{}", p.value)).collect();
            if !rules.is_empty() {
                params.push(("recur", rules.join("\n")));
            }
            params.push(("ctz", tz.name().to_owned()));
        }
    }
    params.push(("dates", dates));
    if let Some(d) = &o.description {
        params.push(("details", d.clone()));
    }
    if let Some(l) = &o.location {
        params.push(("location", l.clone()));
    }
    Url::parse_with_params("https://calendar.google.com/calendar/render", params)
        .map(String::from)
        .unwrap_or_default()
}

/// Outlook.com's compose link (single events only: it can't take a rule).
pub(super) fn outlook_link(o: &Occurrence, tz: Tz) -> String {
    let iso = |l: Local| match l {
        Local::Date(d) => d.format("%Y-%m-%d").to_string(),
        Local::DateTime(_) => l
            .instant(tz)
            .with_timezone(&Utc)
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string(),
    };
    let mut params = vec![
        ("path", "/calendar/action/compose".to_owned()),
        ("rru", "addevent".into()),
        ("subject", o.title.clone()),
        ("startdt", iso(o.start)),
        ("enddt", iso(o.end)),
        ("allday", o.all_day.to_string()),
    ];
    if let Some(d) = &o.description {
        params.push(("body", d.clone()));
    }
    if let Some(l) = &o.location {
        params.push(("location", l.clone()));
    }
    Url::parse_with_params("https://outlook.live.com/calendar/0/action/compose", params)
        .map(String::from)
        .unwrap_or_default()
}
