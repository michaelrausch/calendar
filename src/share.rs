//! Public share links for events: a page anyone with the link can open, and the
//! event as an `.ics` file they can add to their own calendar.
//!
//! Sharing puts a random token on the event (`X-CALENDAR-SHARE-TOKEN`), and a
//! link only works while its token matches. Stopping sharing removes the token,
//! so old links stop working. The link names the calendar and resource, so
//! moving the event to another calendar also retires it.

use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{StatusCode, header},
    response::Response,
    routing::get,
};
use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Timelike, Utc};
use chrono_tz::Tz;
use url::Url;

use crate::{
    caldav,
    events::{self, Occurrence},
    ical::{
        self, Component, Property,
        time::{TzResolver, localize},
    },
    model::{Local, ObjectRef, Range},
    recurrence::Span,
    state::AppState,
};

pub const TOKEN_PROP: &str = "X-CALENDAR-SHARE-TOKEN";

/// The share token on an object's events, if it has been shared.
pub fn token_of(cal: &Component) -> Option<String> {
    cal.children("VEVENT").find_map(|e| e.text(TOKEN_PROP))
}

/// Mark every VEVENT in the object as shared, keeping an existing token so
/// links already handed out keep working. `None` if there is no event.
pub fn add_token(cal: &mut Component) -> Option<String> {
    cal.children("VEVENT").next()?;
    let token = token_of(cal).unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    for ev in cal.children_mut("VEVENT") {
        ev.set(Property::new(TOKEN_PROP, token.clone()));
    }
    Some(token)
}

pub fn remove_token(cal: &mut Component) {
    for ev in cal.children_mut("VEVENT") {
        ev.remove(TOKEN_PROP);
    }
}

/// `/e/{calendar}/{resource without .ics}/{token}`, percent-encoded.
pub fn share_path(calendar: &str, resource: &str, token: &str) -> String {
    let stem = resource.strip_suffix(".ics").unwrap_or(resource);
    path(&["e", calendar, stem, token])
}

fn path(segments: &[&str]) -> String {
    let mut u = Url::parse("http://x/").expect("valid base");
    u.path_segments_mut().expect("base URL").extend(segments);
    u.path().to_owned()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/e/{calendar}/{stem}/{token}", get(page))
        .route("/e/{calendar}/{stem}/{token}/event.ics", get(download))
}

enum Problem {
    /// Wrong token, unshared, deleted or moved: all look the same from outside.
    Gone,
    Server,
}

async fn load(state: &AppState, calendar: &str, stem: &str, token: &str) -> Result<Component, Problem> {
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Problem::Gone);
    }
    let mut found = None;
    for resource in [format!("{stem}.ics"), stem.to_owned()] {
        match state.caldav.get_object(calendar, &resource).await {
            Ok(obj) => {
                found = Some(obj);
                break;
            }
            Err(caldav::Error::NotFound) => continue,
            Err(e) => {
                tracing::error!(error = %e, "loading a shared event");
                return Err(Problem::Server);
            }
        }
    }
    let obj = found.ok_or(Problem::Gone)?;
    let cal = ical::parse_calendar(&obj.data).map_err(|_| Problem::Gone)?;
    match token_of(&cal) {
        Some(t) if same(&t, token) => Ok(cal),
        _ => Err(Problem::Gone),
    }
}

/// Compare without exiting early, so timing doesn't reveal the token.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ---- the .ics file ----

async fn download(
    State(state): State<AppState>,
    Path((calendar, stem, token)): Path<(String, String, String)>,
) -> Response {
    let cal = match load(&state, &calendar, &stem, &token).await {
        Ok(c) => c,
        Err(p) => return problem_page(p),
    };
    let title = cal
        .children("VEVENT")
        .find_map(|e| e.text("SUMMARY"))
        .unwrap_or_default();
    Response::builder()
        .header(header::CONTENT_TYPE, "text/calendar; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}.ics\"", slug(&title)),
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(public_ics(&cal, Utc::now())))
        .expect("valid response")
}

/// What a shared copy keeps: the event itself, not alarms, attendees, the share
/// token or other clients' private properties.
const PUBLIC_PROPS: &[&str] = &[
    "UID",
    "DTSTAMP",
    "DTSTART",
    "DTEND",
    "DURATION",
    "RRULE",
    "RDATE",
    "EXDATE",
    "RECURRENCE-ID",
    "SUMMARY",
    "LOCATION",
    "DESCRIPTION",
    "URL",
    "STATUS",
    "SEQUENCE",
    "TRANSP",
    "GEO",
    "CATEGORIES",
    "CREATED",
    "LAST-MODIFIED",
];

pub fn public_ics(cal: &Component, now: DateTime<Utc>) -> String {
    let mut out = Component::new("VCALENDAR");
    out.properties.extend([
        Property::new("VERSION", "2.0"),
        Property::new("PRODID", "-//calendar//shared event//EN"),
        Property::new("CALSCALE", "GREGORIAN"),
        Property::new("METHOD", "PUBLISH"),
    ]);
    for c in &cal.components {
        match c.name.as_str() {
            "VTIMEZONE" => out.components.push(c.clone()),
            "VEVENT" => {
                let mut ev = Component::new("VEVENT");
                ev.properties = c
                    .properties
                    .iter()
                    .filter(|p| PUBLIC_PROPS.iter().any(|k| p.name.eq_ignore_ascii_case(k)))
                    .cloned()
                    .collect();
                if ev.prop("DTSTAMP").is_none() {
                    ev.properties
                        .push(Property::new("DTSTAMP", now.format("%Y%m%dT%H%M%SZ").to_string()));
                }
                out.components.push(ev);
            }
            _ => {}
        }
    }
    out.to_ics()
}

fn slug(title: &str) -> String {
    let mut s = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
        if s.len() >= 60 {
            break;
        }
    }
    let s = s.trim_end_matches('-');
    if s.is_empty() { "event".into() } else { s.to_owned() }
}

// ---- the page ----

async fn page(
    State(state): State<AppState>,
    Path((calendar, stem, token)): Path<(String, String, String)>,
) -> Response {
    let cal = match load(&state, &calendar, &stem, &token).await {
        Ok(c) => c,
        Err(p) => return problem_page(p),
    };
    let tz = state.timezone;
    let Some(view) = View::build(&cal, tz, Utc::now().with_timezone(&tz)) else {
        return problem_page(Problem::Gone);
    };
    let color = calendar_color(&state, &calendar).await;
    let ics = path(&["e", &calendar, &stem, &token, "event.ics"]);
    html(StatusCode::OK, &color, &view.render(&ics, tz))
}

/// What the page shows: the next occurrence, or the last one if it's over.
struct View {
    occ: Occurrence,
    past: bool,
    start: DateTime<Tz>,
    end: DateTime<Tz>,
    repeats: Option<String>,
    google: String,
    outlook: Option<String>,
}

impl View {
    fn build(cal: &Component, tz: Tz, now: DateTime<Tz>) -> Option<View> {
        let obj = ObjectRef {
            calendar: "",
            resource: "",
            etag: None,
        };
        let within = |start, end| {
            let mut v = events::occurrences(cal, obj, tz, &Range { start, end });
            v.sort_by_key(|o| o.sort_key);
            v
        };
        let (occ, past) = match within(now, now + TimeDelta::days(800)).into_iter().next() {
            Some(o) => (o, false),
            None => (within(now - TimeDelta::days(3650), now).pop()?, true),
        };
        let start = occ.sort_key;
        let end = occ.end.instant(tz);
        let repeats = occ
            .recurring
            .then(|| describe_rule(cal).unwrap_or_else(|| "Repeats on several dates".into()));
        let google = google_link(cal, &occ, tz);
        let outlook = (!occ.recurring).then(|| outlook_link(&occ, tz));
        Some(View {
            occ,
            past,
            start,
            end,
            repeats,
            google,
            outlook,
        })
    }

    fn render(&self, ics: &str, tz: Tz) -> String {
        let o = &self.occ;
        let title = if o.title.is_empty() { "Untitled event" } else { &o.title };
        let cancelled = o.status.as_deref() == Some("CANCELLED");
        let (date_line, time_line) = when_lines(o, self.start, self.end);
        let day = match o.start {
            Local::Date(d) => d,
            Local::DateTime(dt) => dt.date(),
        };
        let stamp = |l: Local, at: DateTime<Tz>| match l {
            Local::Date(d) => d.format("%Y-%m-%d").to_string(),
            Local::DateTime(_) => at.with_timezone(&Utc).to_rfc3339(),
        };

        let mut summary = format!("{date_line} · {time_line}");
        if let Some(loc) = &o.location {
            summary.push_str(" · ");
            summary.push_str(loc);
        }

        let mut b = String::new();
        b.push_str(&format!(
            r#"<body data-start="{}" data-end="{}" data-allday="{}" data-tz="{}">"#,
            esc(&stamp(o.start, self.start)),
            esc(&stamp(o.end, self.end)),
            if o.all_day { 1 } else { 0 },
            esc(tz.name()),
        ));
        b.push_str(&format!(
            r#"<main class="card{}"><header class="hero"><div class="tile" aria-hidden="true"><span class="m">{}</span><span class="d">{}</span><span class="w">{}</span></div><div class="head"><p class="eyebrow">{}</p><h1>{}</h1><p class="soon" id="soon" hidden></p></div></header>"#,
            if cancelled { " cancelled" } else { "" },
            day.format("%b").to_string().to_uppercase(),
            day.format("%-d"),
            day.format("%a"),
            if self.past || cancelled { "Event" } else { "Save the date" },
            esc(title),
        ));
        if cancelled {
            b.push_str(r#"<p class="note">This event has been cancelled.</p>"#);
        } else if self.past {
            b.push_str(r#"<p class="note past">This event has already happened.</p>"#);
        }

        b.push_str(r#"<ul class="facts">"#);
        b.push_str(&format!(
            r#"<li><span class="ic">{CLOCK}</span><div><strong>{}</strong><span>{}</span><span class="yours" id="yours" hidden></span></div></li>"#,
            esc(&date_line),
            esc(&time_line),
        ));
        if let Some(r) = &self.repeats {
            b.push_str(&format!(
                r#"<li><span class="ic">{REPEAT}</span><div><strong>{}</strong><span>{}</span></div></li>"#,
                esc(r),
                if self.past { "" } else { "Showing the next one" },
            ));
        }
        if let Some(loc) = &o.location {
            let href = if loc.starts_with("http://") || loc.starts_with("https://") {
                loc.clone()
            } else {
                Url::parse_with_params("https://www.google.com/maps/search/", [("api", "1"), ("query", loc.as_str())])
                    .map(String::from)
                    .unwrap_or_default()
            };
            b.push_str(&format!(
                r#"<li><span class="ic">{PIN}</span><div><strong><a href="{}" target="_blank" rel="noopener noreferrer">{}</a></strong><span>Open in maps</span></div></li>"#,
                esc(&href),
                esc(loc),
            ));
        }
        b.push_str("</ul>");

        if let Some(d) = &o.description {
            b.push_str(&format!(r#"<div class="desc">{}</div>"#, linkify(d)));
        }

        if !cancelled {
            b.push_str(&format!(
                r#"<section class="add"><h2>Add to your calendar</h2><div class="btns"><a class="btn primary" href="{ics}" download>{PLUS}Apple Calendar</a><a class="btn" href="{}" target="_blank" rel="noopener noreferrer">Google{OUT}</a>"#,
                esc(&self.google),
            ));
            if let Some(ol) = &self.outlook {
                b.push_str(&format!(
                    r#"<a class="btn" href="{}" target="_blank" rel="noopener noreferrer">Outlook{OUT}</a>"#,
                    esc(ol),
                ));
            }
            b.push_str(&format!(
                r#"</div><p class="fine">Using something else? <a href="{ics}" download>Download the .ics file</a>; it opens in any calendar app.</p></section>"#,
            ));
        }
        b.push_str("</main>");
        b.push_str(&format!("<script>{SCRIPT}</script></body>"));

        shell(title, &summary, &b)
    }
}

/// The date line and the time line, in the configured zone.
fn when_lines(o: &Occurrence, start: DateTime<Tz>, end: DateTime<Tz>) -> (String, String) {
    const LONG: &str = "%A %-d %B %Y";
    if let (Local::Date(s), Local::Date(e)) = (o.start, o.end) {
        let last = (e - TimeDelta::days(1)).max(s);
        return if last == s {
            (s.format(LONG).to_string(), "All day".into())
        } else {
            (
                date_range(s, last),
                format!("All day · {} days", (last - s).num_days() + 1),
            )
        };
    }
    let zone = start.format("%Z").to_string();
    // An event ending at midnight still belongs to the day it started.
    let same_day = start.date_naive() == end.date_naive()
        || (end.time() == NaiveTime::MIN && end.date_naive() == start.date_naive() + TimeDelta::days(1));
    if end <= start {
        (start.format(LONG).to_string(), format!("{} {zone}", clock(start)))
    } else if same_day {
        (
            start.format(LONG).to_string(),
            format!("{} – {} {zone}", clock(start), clock(end)),
        )
    } else {
        (
            format!("{} – {}", start.format("%a %-d %b"), end.format("%a %-d %b %Y")),
            format!(
                "{} {} – {} {} {zone}",
                start.format("%a"),
                clock(start),
                end.format("%a"),
                clock(end)
            ),
        )
    }
}

fn clock(t: DateTime<Tz>) -> String {
    if t.minute() == 0 {
        t.format("%-I %P").to_string()
    } else {
        t.format("%-I:%M %P").to_string()
    }
}

fn date_range(a: NaiveDate, b: NaiveDate) -> String {
    use chrono::Datelike;
    if a.year() == b.year() && a.month() == b.month() {
        format!("{} – {}", a.format("%-d"), b.format("%-d %B %Y"))
    } else if a.year() == b.year() {
        format!("{} – {}", a.format("%-d %B"), b.format("%-d %B %Y"))
    } else {
        format!("{} – {}", a.format("%-d %B %Y"), b.format("%-d %B %Y"))
    }
}

/// "Every week on Monday and Wednesday, until 3 March 2027" from the RRULE.
fn describe_rule(cal: &Component) -> Option<String> {
    let master = cal
        .children("VEVENT")
        .find(|e| e.prop("RECURRENCE-ID").is_none())?;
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

fn google_stamp(l: Local, tz: Tz) -> String {
    match l {
        Local::Date(d) => d.format("%Y%m%d").to_string(),
        Local::DateTime(dt) => localize(tz, dt).with_timezone(&Utc).format("%Y%m%dT%H%M%SZ").to_string(),
    }
}

/// Google Calendar's "add event" link. A repeating event links the whole series
/// from its first occurrence.
fn google_link(cal: &Component, o: &Occurrence, tz: Tz) -> String {
    let mut dates = format!("{}/{}", google_stamp(o.start, tz), google_stamp(o.end, tz));
    let mut params: Vec<(&str, String)> = vec![("action", "TEMPLATE".into()), ("text", o.title.clone())];
    if o.recurring {
        let master = cal.children("VEVENT").find(|e| e.prop("RECURRENCE-ID").is_none());
        let resolver = TzResolver::new(tz, cal);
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
fn outlook_link(o: &Occurrence, tz: Tz) -> String {
    let iso = |l: Local| match l {
        Local::Date(d) => d.format("%Y-%m-%d").to_string(),
        Local::DateTime(dt) => localize(tz, dt).with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string(),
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

async fn calendar_color(state: &AppState, id: &str) -> String {
    state
        .caldav
        .list_calendars()
        .await
        .ok()
        .and_then(|cs| cs.into_iter().find(|c| c.id == id))
        .and_then(|c| c.color)
        .filter(|c| c.is_ascii() && c.len() >= 7 && c.starts_with('#') && c[1..7].bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|c| c[..7].to_owned())
        .unwrap_or_else(|| "#2563eb".into())
}

/// Dark or light text on top of `hex`.
fn ink_for(hex: &str) -> &'static str {
    let ch = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
    let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let l = 0.2126 * lin(ch(1)) + 0.7152 * lin(ch(3)) + 0.0722 * lin(ch(5));
    if l > 0.45 { "#1c1b19" } else { "#ffffff" }
}

fn problem_page(p: Problem) -> Response {
    let (status, heading, text) = match p {
        Problem::Gone => (
            StatusCode::NOT_FOUND,
            "This link doesn't work anymore",
            "The event may have been deleted, moved, or is no longer shared. Ask whoever sent it for a new link.",
        ),
        Problem::Server => (
            StatusCode::BAD_GATEWAY,
            "Couldn't load this event",
            "Something went wrong on our side. Try again in a moment.",
        ),
    };
    let body = format!(
        r#"<body><main class="card"><header class="hero"><div class="head"><p class="eyebrow">Shared event</p><h1>{heading}</h1></div></header><p class="lost">{text}</p></main></body>"#
    );
    html(status, "#7b776e", &shell(heading, text, &body))
}

fn html(status: StatusCode, color: &str, doc: &str) -> Response {
    let doc = doc
        .replacen("{{COLOR}}", color, 2)
        .replacen("{{INK}}", ink_for(color), 1);
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'",
        )
        .body(Body::from(doc))
        .expect("valid response")
}

fn shell(title: &str, description: &str, body: &str) -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="robots" content="noindex"><title>{t}</title><meta property="og:type" content="website"><meta property="og:title" content="{t}"><meta property="og:description" content="{d}"><meta name="description" content="{d}"><meta name="theme-color" content="{{{{COLOR}}}}"><style>:root{{--c:{{{{COLOR}}}};--ink:{{{{INK}}}}}}{STYLE}</style></head>{body}</html>"#,
        t = esc(title),
        d = esc(description),
    )
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Escape text and turn bare http(s) URLs into links.
fn linkify(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let next = ["https://", "http://"]
            .iter()
            .filter_map(|p| rest.find(p))
            .min();
        let Some(at) = next else {
            out.push_str(&esc(rest));
            return out;
        };
        out.push_str(&esc(&rest[..at]));
        let tail = &rest[at..];
        let mut len = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .unwrap_or(tail.len());
        while len > 0 && tail[..len].ends_with(['.', ',', ')', ';', ':', '!', '?']) {
            len -= 1;
        }
        let url = &tail[..len];
        if url.len() <= "https://".len() {
            out.push_str(&esc(url));
        } else {
            out.push_str(&format!(
                r#"<a href="{0}" target="_blank" rel="noopener noreferrer">{0}</a>"#,
                esc(url)
            ));
        }
        rest = &tail[len.max(1)..];
        if len == 0 {
            out.push_str(&esc(&tail[..1]));
        }
    }
}

const CLOCK: &str = r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/></svg>"#;
const REPEAT: &str = r#"<svg viewBox="0 0 24 24"><path d="m17 2 3 3-3 3"/><path d="M4 11V9a4 4 0 0 1 4-4h12"/><path d="m7 22-3-3 3-3"/><path d="M20 13v2a4 4 0 0 1-4 4H4"/></svg>"#;
const PIN: &str = r#"<svg viewBox="0 0 24 24"><path d="M12 21s-7-6.2-7-11.5a7 7 0 0 1 14 0C19 14.8 12 21 12 21Z"/><circle cx="12" cy="9.5" r="2.5"/></svg>"#;
const PLUS: &str = r#"<svg viewBox="0 0 24 24"><rect x="3" y="4.5" width="18" height="16" rx="3"/><path d="M3 9.5h18M8 2.5v4M16 2.5v4M12 12.5v5M9.5 15h5"/></svg>"#;
const OUT: &str = r#"<svg viewBox="0 0 24 24"><path d="M7 17 17 7M9 7h8v8"/></svg>"#;

const STYLE: &str = r#"
:root{--bg:#f4f1ec;--card:rgb(255 254 251/.8);--tile:#fffefb;--text:#1c1b19;--muted:#77726a;--line:rgb(28 27 25/.08);
--serif:"Iowan Old Style","Palatino Linotype",Palatino,"Book Antiqua",Georgia,serif;color-scheme:light dark;
--tint:color-mix(in oklab,var(--c) 72%,var(--text))}
@media (prefers-color-scheme:dark){:root{--bg:#0e0d12;--card:rgb(26 25 31/.74);--tile:#1d1c23;--text:#f1efea;--muted:#a29e97;--line:rgb(255 255 255/.08);
--tint:color-mix(in oklab,var(--c) 45%,var(--text))}}
*{box-sizing:border-box}[hidden]{display:none!important}
html,body{margin:0;min-height:100%}
body{min-height:100dvh;display:grid;place-items:center;padding:clamp(1rem,5vw,3.5rem) 1rem;
font:15px/1.55 ui-sans-serif,system-ui,-apple-system,"Segoe UI",sans-serif;color:var(--text);-webkit-font-smoothing:antialiased;
background:
radial-gradient(60rem 40rem at -5% -15%,color-mix(in oklab,var(--c) 40%,transparent),transparent 65%),
radial-gradient(48rem 34rem at 110% 15%,color-mix(in oklab,var(--c) 22%,rgb(255 170 120/.16)),transparent 62%),
radial-gradient(44rem 32rem at 40% 125%,color-mix(in oklab,var(--c) 22%,rgb(140 170 255/.14)),transparent 60%),
var(--bg);background-attachment:fixed}
.card{width:min(34rem,100%);background:var(--card);-webkit-backdrop-filter:blur(28px) saturate(1.5);backdrop-filter:blur(28px) saturate(1.5);
border:1px solid var(--line);border-radius:28px;overflow:hidden;
box-shadow:0 1px 2px rgb(0 0 0/.04),0 50px 90px -40px color-mix(in oklab,var(--c) 55%,rgb(0 0 0/.55));
animation:rise .8s cubic-bezier(.2,.8,.2,1) both}
@keyframes rise{from{opacity:0;transform:translateY(16px) scale(.985)}}
.hero{display:flex;gap:1.3rem;align-items:flex-start;padding:2rem 2rem 1.6rem;
background:linear-gradient(160deg,color-mix(in oklab,var(--c) 22%,transparent),transparent 85%);border-bottom:1px solid var(--line)}
.head{min-width:0}
.tile{flex:none;width:4.75rem;border-radius:16px;overflow:hidden;background:var(--tile);text-align:center;
box-shadow:0 14px 28px -14px color-mix(in oklab,var(--c) 75%,black),0 0 0 1px var(--line);animation:rise .8s .1s cubic-bezier(.2,.8,.2,1) both}
.tile .m{display:block;background:var(--c);color:var(--ink);font-size:.7rem;font-weight:700;letter-spacing:.16em;padding:.32rem 0 .26rem}
.tile .d{display:block;font:400 2.5rem/1 var(--serif);padding:.5rem 0 .1rem}
.tile .w{display:block;font-size:.66rem;color:var(--muted);padding-bottom:.55rem;text-transform:uppercase;letter-spacing:.12em}
.eyebrow{margin:.15rem 0 .4rem;font-size:.7rem;font-weight:650;letter-spacing:.16em;text-transform:uppercase;color:var(--tint)}
h1{margin:0;font:400 clamp(1.9rem,6.5vw,2.65rem)/1.06 var(--serif);letter-spacing:-.01em;overflow-wrap:anywhere;text-wrap:balance}
.cancelled h1{text-decoration:line-through;text-decoration-thickness:2px}
.soon{display:inline-flex;align-items:center;gap:.45rem;margin:.8rem 0 0;font-size:.8rem;font-weight:550;padding:.22rem .7rem;border-radius:999px;
background:color-mix(in oklab,var(--c) 18%,transparent);color:var(--tint)}
.soon::before{content:"";width:.45rem;height:.45rem;border-radius:50%;background:var(--c)}
.soon.live::before{animation:pulse 1.8s infinite}
@keyframes pulse{50%{box-shadow:0 0 0 5px color-mix(in oklab,var(--c) 25%,transparent)}}
.note{margin:1.1rem 2rem 0;padding:.7rem .95rem;border-radius:14px;font-size:.88rem;background:rgb(229 72 77/.12);color:color-mix(in oklab,#e5484d 80%,var(--text))}
.note.past{background:var(--line);color:var(--muted)}
.facts{list-style:none;margin:0;padding:1.4rem 2rem .4rem;display:grid;gap:1.1rem}
.facts li{display:flex;gap:.95rem;align-items:flex-start;animation:rise .8s .15s cubic-bezier(.2,.8,.2,1) both}
.facts li:nth-child(2){animation-delay:.2s}.facts li:nth-child(3){animation-delay:.25s}
.ic{flex:none;width:2.35rem;height:2.35rem;border-radius:12px;display:grid;place-items:center;
background:color-mix(in oklab,var(--c) 18%,transparent);color:var(--tint)}
.ic svg,.btn svg{width:1.1rem;height:1.1rem;fill:none;stroke:currentColor;stroke-width:1.7;stroke-linecap:round;stroke-linejoin:round}
.facts div{min-width:0;padding-top:.05rem}
.facts strong{display:block;font-weight:600;overflow-wrap:anywhere}
.facts div>span{display:block;color:var(--muted);font-size:.9rem}
.facts .yours{margin-top:.15rem;color:var(--tint)}
.facts a{color:inherit;text-decoration-color:color-mix(in oklab,var(--c) 50%,transparent);text-underline-offset:3px}
.desc{margin:.9rem 2rem 0;padding:1.1rem 0 0;border-top:1px solid var(--line);white-space:pre-wrap;overflow-wrap:anywhere;font-size:.95rem}
.desc a{color:var(--tint)}
.add{margin:1.6rem 1rem 1rem;padding:1.3rem 1.25rem 1.15rem;border-radius:20px;
background:color-mix(in oklab,var(--c) 8%,transparent);border:1px solid color-mix(in oklab,var(--c) 16%,transparent)}
.add h2{margin:0 0 .85rem;font-size:.7rem;font-weight:650;letter-spacing:.16em;text-transform:uppercase;color:var(--muted)}
.btns{display:flex;flex-wrap:wrap;gap:.55rem}
.btn{display:inline-flex;align-items:center;gap:.45rem;padding:.68rem 1.1rem;border-radius:999px;font-weight:600;font-size:.9rem;text-decoration:none;
color:var(--text);background:var(--tile);border:1px solid var(--line);transition:transform .15s,box-shadow .15s}
.btn:hover{transform:translateY(-1px);box-shadow:0 10px 20px -12px rgb(0 0 0/.4)}
.btn:focus-visible{outline:2px solid var(--c);outline-offset:2px}
.btn.primary{background:var(--c);color:var(--ink);border-color:transparent;box-shadow:0 12px 24px -14px var(--c)}
.btn svg{width:1rem;height:1rem}
.fine{margin:.95rem 0 0;font-size:.8rem;color:var(--muted)}.fine a{color:inherit}
.lost{margin:0;padding:1.4rem 2rem 2rem;color:var(--muted)}
@media (max-width:480px){.hero{padding:1.5rem 1.25rem 1.3rem;gap:1rem}.facts{padding-inline:1.25rem}.desc,.note{margin-inline:1.25rem}.add{margin-inline:.6rem}.tile{width:4.1rem}.tile .d{font-size:2.1rem}.lost{padding-inline:1.25rem}}
@media (prefers-reduced-motion:reduce){*{animation:none!important;transition:none!important}}
"#;

const SCRIPT: &str = r#"(()=>{const b=document.body.dataset,allDay=b.allday==="1";
const parse=v=>allDay?new Date(+v.slice(0,4),+v.slice(5,7)-1,+v.slice(8,10)):new Date(v);
const s=parse(b.start),e=parse(b.end),now=new Date();
const soon=document.getElementById("soon");
if(soon&&!document.querySelector(".note")){let t="";
if(now>=s&&now<e){t=allDay?"Today":"Happening now";soon.classList.add("live")}
else if(s>now){const rtf=new Intl.RelativeTimeFormat(undefined,{numeric:"auto"});
const day=d=>new Date(d.getFullYear(),d.getMonth(),d.getDate());
const days=Math.round((day(s)-day(now))/864e5),mins=Math.round((s-now)/6e4);
if(!allDay&&mins<60)t=rtf.format(mins,"minute");else if(!allDay&&mins<720)t=rtf.format(Math.round(mins/60),"hour");
else if(days<14)t=rtf.format(days,"day");else if(days<60)t=rtf.format(Math.round(days/7),"week");else t=rtf.format(Math.round(days/30.4),"month");
t=t[0].toUpperCase()+t.slice(1)}
if(t){soon.textContent=t;soon.hidden=false}}
const yours=document.getElementById("yours");
if(yours&&!allDay&&b.tz){const o={weekday:"short",day:"numeric",month:"short",hour:"numeric",minute:"2-digit"};
const here=new Intl.DateTimeFormat(undefined,o).format(s),there=new Intl.DateTimeFormat(undefined,{...o,timeZone:b.tz}).format(s);
if(here!==there){yours.textContent="Your time: "+here+" – "+new Intl.DateTimeFormat(undefined,{hour:"numeric",minute:"2-digit",timeZoneName:"short"}).format(e);yours.hidden=false}}})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:u1\r\nDTSTAMP:20261201T000000Z\r\nDTSTART;TZID=Pacific/Auckland:20261210T090000\r\nDTEND;TZID=Pacific/Auckland:20261210T103000\r\nSUMMARY:Picnic <3\r\nLOCATION:Botanic Garden\r\nATTENDEE:mailto:a@example.com\r\nX-CALENDAR-SHARE-TOKEN:0123456789abcdef0123456789abcdef\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn tokens_are_added_once_and_removed() {
        let mut cal = ical::parse_calendar(EVENT).unwrap();
        remove_token(&mut cal);
        assert_eq!(token_of(&cal), None);
        let t = add_token(&mut cal).unwrap();
        assert_eq!(t.len(), 32);
        assert_eq!(add_token(&mut cal).unwrap(), t, "sharing again keeps the link");
    }

    #[test]
    fn public_copy_drops_private_parts() {
        let cal = ical::parse_calendar(EVENT).unwrap();
        let ics = public_ics(&cal, Utc::now());
        assert!(ics.contains("SUMMARY:Picnic <3"));
        assert!(ics.contains("METHOD:PUBLISH"));
        assert!(!ics.contains("ATTENDEE"));
        assert!(!ics.contains("VALARM"));
        assert!(!ics.contains(TOKEN_PROP));
    }

    #[test]
    fn page_escapes_and_describes() {
        let cal = ical::parse_calendar(EVENT).unwrap();
        let tz = chrono_tz::Pacific::Auckland;
        let now = localize(tz, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap().and_time(NaiveTime::MIN));
        let view = View::build(&cal, tz, now).unwrap();
        let html = view.render("/e/x/y/z/event.ics", tz);
        assert!(html.contains("Picnic &lt;3"));
        assert!(!html.contains("Picnic <3"));
        assert!(html.contains("Thursday 10 December 2026"));
        assert!(html.contains("9 am – 10:30 am NZDT"));
        assert!(html.contains("calendar.google.com"));
        assert!(html.contains("outlook.live.com"));
    }

    /// Writes a sample page for eyeballing: `SHARE_PREVIEW=/tmp/x.html cargo test share::tests::preview -- --ignored`.
    #[test]
    #[ignore]
    fn preview() {
        let Ok(path) = std::env::var("SHARE_PREVIEW") else { return };
        let cal = ical::parse_calendar(&EVENT.replace(
            "LOCATION:Botanic Garden\r\n",
            "LOCATION:Botanic Garden\r\nDESCRIPTION:Bring a blanket and something to share.\\nPlan B if it rains: https://example.com/plan-b\r\n",
        ))
        .unwrap();
        let tz = chrono_tz::Pacific::Auckland;
        let now = localize(tz, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap().and_time(NaiveTime::MIN));
        let doc = View::build(&cal, tz, now).unwrap().render("event.ics", tz);
        let color = "#2f45d8";
        let doc = doc.replacen("{{COLOR}}", color, 2).replacen("{{INK}}", ink_for(color), 1);
        std::fs::write(path, doc).unwrap();
    }

    #[test]
    fn share_paths_are_encoded() {
        assert_eq!(share_path("my cal", "a b.ics", "t"), "/e/my%20cal/a%20b/t");
    }

    #[test]
    fn links_in_text() {
        assert_eq!(
            linkify("See https://x.org/a. <b>"),
            r#"See <a href="https://x.org/a" target="_blank" rel="noopener noreferrer">https://x.org/a</a>. &lt;b&gt;"#
        );
        assert_eq!(linkify("http:// alone"), "http:// alone");
    }

    #[test]
    fn rule_descriptions() {
        let cal = ical::parse_calendar("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:r\nDTSTART:20261201T090000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;UNTIL=20270303T000000Z\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        assert_eq!(
            describe_rule(&cal).unwrap(),
            "Every week on Monday and Wednesday, until 3 March 2027"
        );
    }
}
