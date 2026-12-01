//! The HTML share page.

use axum::{body::Body, http::StatusCode, http::header, response::Response};
use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Timelike, Utc};
use chrono_tz::Tz;
use url::Url;

use super::{
    describe::describe_rule,
    links::{google_link, outlook_link},
};
use crate::{
    events::{self, Occurrence},
    ical::Component,
    model::{Local, ObjectRef, Range},
};

/// Why a share link shows no event.
pub(super) enum Problem {
    /// Wrong token, unshared, deleted or moved: all look the same from outside.
    Gone,
    Server,
}

/// What the page shows: the next occurrence, or the last one if it's over.
pub(super) struct View {
    occ: Occurrence,
    past: bool,
    start: DateTime<Tz>,
    end: DateTime<Tz>,
    repeats: Option<String>,
    google: String,
    outlook: Option<String>,
}

impl View {
    pub(super) fn build(cal: &Component, tz: Tz, now: DateTime<Tz>) -> Option<View> {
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

    /// The whole document; `ics` is the path of the download.
    pub(super) fn render(&self, ics: &str, tz: Tz) -> String {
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

/// Dark or light text on top of `hex`.
pub(super) fn ink_for(hex: &str) -> &'static str {
    let ch = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
    let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let l = 0.2126 * lin(ch(1)) + 0.7152 * lin(ch(3)) + 0.0722 * lin(ch(5));
    if l > 0.45 { "#1c1b19" } else { "#ffffff" }
}

pub(super) fn problem_page(p: Problem) -> Response {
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

/// The response for a rendered document, themed with the calendar's `color`.
pub(super) fn html(status: StatusCode, color: &str, doc: &str) -> Response {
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
pub(super) fn linkify(text: &str) -> String {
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

const STYLE: &str = include_str!("style.css");
const SCRIPT: &str = include_str!("script.js");
