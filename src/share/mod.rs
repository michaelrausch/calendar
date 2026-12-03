//! Public share links for events: a page anyone with the link can open, and the
//! event as an `.ics` file they can add to their own calendar.
//!
//! Sharing puts a random token on the event (`X-CALENDAR-SHARE-TOKEN`), and a
//! link only works while its token matches. Stopping sharing removes the token,
//! so old links stop working. The link names the calendar and resource, so
//! moving the event to another calendar also retires it.
//!
//! - [`token`]: the token on the event and the public path
//! - [`ics`]: the public copy of the event
//! - `page`, `links`, `describe`: the HTML page (styles and script beside it)

mod describe;
pub mod ics;
mod links;
mod page;
pub mod token;

use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{StatusCode, header},
    response::Response,
    routing::get,
};
use chrono::Utc;

pub use self::{
    ics::public_ics,
    token::{TOKEN_PROP, add_token, remove_token, share_path, token_of},
};
use self::{
    ics::slug,
    page::{Problem, View, html, problem_page},
    token::{path, same, well_formed},
};
use crate::{
    caldav,
    error::AppError,
    ical::{self, Component},
    state::{AppState, UserState},
};

/// Whose calendar a share link opens. The link names only the calendar, the
/// event and a secret token, so the `shares` table says which user made it. Links
/// made before that table existed have no row; they are the owner's.
async fn locate(state: &AppState, calendar: &str, stem: &str, token: &str) -> Result<UserState, Problem> {
    if !well_formed(token) {
        return Err(Problem::Gone);
    }
    let server_error = |what: &str, e: &dyn std::fmt::Display| {
        tracing::error!(error = %e, "{what}");
        Problem::Server
    };
    let user = match state.store.share(token).await {
        Ok(Some(share)) => {
            // The link must name the item the token was made for.
            let stem_of = |r: &str| r.strip_suffix(".ics").unwrap_or(r).to_owned();
            if share.calendar != calendar || stem_of(&share.resource) != stem {
                return Err(Problem::Gone);
            }
            state.user_state(&share.user_id).await
        }
        Ok(None) => state.owner_state().await,
        Err(e) => return Err(server_error("looking up a share link", &e)),
    };
    match user {
        Ok(user) => Ok(user),
        // Their calendar account is gone, so the event is too.
        Err(AppError::NotConnected(_)) => Err(Problem::Gone),
        Err(e) => Err(server_error("opening the calendar of a shared event", &e)),
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/e/{calendar}/{stem}/{token}", get(page))
        .route("/e/{calendar}/{stem}/{token}/event.ics", get(download))
}

/// The shared object, if the link is valid. Tries `{stem}.ics`, then `{stem}`.
async fn load(state: &UserState, calendar: &str, stem: &str, token: &str) -> Result<Component, Problem> {
    if !well_formed(token) {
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

async fn download(
    State(state): State<AppState>,
    Path((calendar, stem, token)): Path<(String, String, String)>,
) -> Response {
    let state = match locate(&state, &calendar, &stem, &token).await {
        Ok(s) => s,
        Err(p) => return problem_page(p),
    };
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

async fn page(
    State(state): State<AppState>,
    Path((calendar, stem, token)): Path<(String, String, String)>,
) -> Response {
    let state = match locate(&state, &calendar, &stem, &token).await {
        Ok(s) => s,
        Err(p) => return problem_page(p),
    };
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

/// The calendar's colour as `#rrggbb`, or a default blue.
async fn calendar_color(state: &UserState, id: &str) -> String {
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

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, NaiveTime, TimeZone};

    use super::{
        describe::describe_rule,
        page::{ink_for, linkify},
        *,
    };
    use crate::ical::time::localize;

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

    /// The page and the public copy, byte for byte, for a range of events.
    #[test]
    fn page_and_ics_snapshots() {
        use crate::test_util::assert_snapshot;
        let tz = chrono_tz::Pacific::Auckland;
        let now = localize(tz, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap().and_hms_opt(8, 0, 0).unwrap());
        let described = EVENT.replace(
            "LOCATION:Botanic Garden\r\n",
            "LOCATION:Botanic Garden\r\nDESCRIPTION:Bring a blanket & food.\\nPlan B: https://example.com/plan-b\r\n",
        );
        let cases = [
            ("share_page_single", described.clone()),
            (
                "share_page_weekly",
                described.replace("SUMMARY:", "RRULE:FREQ=WEEKLY;BYDAY=TH;COUNT=4\r\nSUMMARY:"),
            ),
            (
                "share_page_all_day",
                EVENT
                    .replace("DTSTART;TZID=Pacific/Auckland:20261210T090000", "DTSTART;VALUE=DATE:20261219")
                    .replace("DTEND;TZID=Pacific/Auckland:20261210T103000", "DTEND;VALUE=DATE:20261222")
                    .replace("LOCATION:Botanic Garden", "LOCATION:https://meet.example.com/x"),
            ),
            (
                "share_page_past",
                EVENT
                    .replace("20261210T090000", "20261110T230000")
                    .replace("20261210T103000", "20261111T013000"),
            ),
            ("share_page_cancelled", EVENT.replace("SUMMARY:", "STATUS:CANCELLED\r\nSUMMARY:")),
        ];
        for (name, ics) in cases {
            let cal = ical::parse_calendar(&ics).unwrap();
            let html = View::build(&cal, tz, now).unwrap().render("/e/c/r/t/event.ics", tz);
            assert_snapshot(name, &html);
        }
        let cal = ical::parse_calendar(&described).unwrap();
        let fixed = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        assert_snapshot("share_public_ics", &public_ics(&cal, fixed));
        let no_stamp = described.replace("DTSTAMP:20261201T000000Z\r\n", "");
        assert_snapshot(
            "share_public_ics_no_stamp",
            &public_ics(&ical::parse_calendar(&no_stamp).unwrap(), fixed),
        );
        assert_eq!(slug("Picnic <3 — at the park!"), "picnic-3-at-the-park");
        assert_eq!(slug("日本"), "event");
        assert_eq!(ink_for("#ffffff"), "#1c1b19");
        assert_eq!(ink_for("#2563eb"), "#ffffff");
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
