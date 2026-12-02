//! The write API end to end (logged in, against a mocked Radicale): what each
//! route answers and exactly what it sends to the calendar server.

mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{assert_snapshot, json_req, normalize_ics, send, signed_in};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as has_header, method, path, path_regex},
};

const EVENT: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Apple Inc.//macOS//EN\r\nBEGIN:VEVENT\r\nUID:u1\r\nDTSTAMP:20261101T000000Z\r\nDTSTART;TZID=Pacific/Auckland:20261209T083000\r\nDTEND;TZID=Pacific/Auckland:20261209T093000\r\nSUMMARY:Old\r\nLOCATION:Room 1\r\nSEQUENCE:2\r\nX-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
const SERIES: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:s1\r\nDTSTART:20261201T200000Z\r\nDTEND:20261201T203000Z\r\nRRULE:FREQ=DAILY\r\nSUMMARY:Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
const TODO: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:t1\r\nDTSTAMP:20261101T000000Z\r\nSUMMARY:Pay rent\r\nDUE;VALUE=DATE:20261203\r\nPRIORITY:5\r\nSTATUS:NEEDS-ACTION\r\nX-TASKS-ORG-ORDER:7\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
const DONE_TODO: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:t1\r\nSUMMARY:Pay rent\r\nSTATUS:COMPLETED\r\nCOMPLETED:20261201T000000Z\r\nPERCENT-COMPLETE:100\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
const REPEATING_TODO: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:t1\r\nSUMMARY:Water plants\r\nDUE;VALUE=DATE:20261202\r\nRRULE:FREQ=WEEKLY;BYDAY=WE,SA;COUNT=5\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// Radicale serves `body` at `/me/{cal}/{res}` with ETag `"server"`.
async fn serve(radicale: &MockServer, at: &str, body: &str) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"server\"")
                .set_body_string(body),
        )
        .mount(radicale)
        .await;
}

/// Radicale accepts a PUT to `at` guarded by the client's ETag `"client"`.
async fn accept_put(radicale: &MockServer, at: &str) {
    Mock::given(method("PUT"))
        .and(path(at))
        .and(has_header("If-Match", "\"client\""))
        .respond_with(ResponseTemplate::new(204).insert_header("ETag", "\"new\""))
        .expect(1)
        .mount(radicale)
        .await;
}

/// The bodies of the PUTs Radicale received, in order.
async fn puts(radicale: &MockServer) -> Vec<String> {
    radicale
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() == "PUT")
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .collect()
}

/// A write request with the CSRF header and, if given, an If-Match.
fn write(m: &str, uri: &str, cookie: &str, etag: Option<&str>, body: Value) -> Request<Body> {
    let mut b = json_req(m, uri, cookie).header("X-Requested-With", "t");
    if let Some(etag) = etag {
        b = b.header("If-Match", etag);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

// ---- events ----

#[tokio::test]
async fn creates_an_event() {
    let (app, radicale, cookie) = signed_in().await;
    Mock::given(method("PUT"))
        .and(path_regex(r"^/me/work/[0-9a-f-]{36}\.ics$"))
        .and(has_header("If-None-Match", "*"))
        .respond_with(ResponseTemplate::new(201).insert_header("ETag", "\"new-etag\""))
        .expect(1)
        .mount(&radicale)
        .await;

    let body = json!({ "title": "Dentist", "location": "Main St", "start": "2026-12-09T08:30", "end": "2026-12-09T09:30" });
    let (status, saved) = send(&app, write("POST", "/api/events/work", &cookie, None, body)).await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let uid = saved["uid"].as_str().unwrap();
    assert_eq!(
        saved,
        json!({ "calendar": "work", "resource": format!("{uid}.ics"), "uid": uid, "etag": "\"new-etag\"" })
    );
    assert_snapshot(
        "create_event",
        &normalize_ics(&puts(&radicale).await[0], &[uid]),
    );
}

#[tokio::test]
async fn write_guards() {
    let (app, _radicale, cookie) = signed_in().await;
    let body = json!({ "title": "x", "start": "2026-12-09", "end": "2026-12-10" });

    // No CSRF header.
    let req = json_req("POST", "/api/events/work", &cookie)
        .body(Body::from(body.to_string()))
        .unwrap();
    assert_eq!(send(&app, req).await.0, StatusCode::FORBIDDEN);

    // No If-Match on an update or delete.
    for (m, uri) in [
        ("PATCH", "/api/events/work/abc.ics"),
        ("DELETE", "/api/events/work/abc.ics"),
        ("POST", "/api/events/work/abc.ics/share"),
        ("DELETE", "/api/events/work/abc.ics/share"),
        ("PATCH", "/api/todos/tasks/t1.ics"),
        ("DELETE", "/api/todos/tasks/t1.ics"),
        ("POST", "/api/todos/tasks/t1.ics/complete"),
    ] {
        let body = json!({ "title": "x", "done": true });
        let (status, err) = send(&app, write(m, uri, &cookie, None, body)).await;
        assert_eq!(status, StatusCode::PRECONDITION_REQUIRED, "{m} {uri}");
        assert_eq!(
            err,
            json!({ "error": "send the item's etag in an If-Match header" })
        );
    }

    // Invalid times are rejected before anything is written.
    let bad = json!({ "title": "x", "start": "2026-12-09T10:00", "end": "2026-12-09T09:00" });
    let (status, err) = send(&app, write("POST", "/api/events/work", &cookie, None, bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err, json!({ "error": "the end can't be before the start" }));
}

#[tokio::test]
async fn edits_an_event_in_place() {
    let (app, radicale, cookie) = signed_in().await;
    serve(&radicale, "/me/work/abc.ics", EVENT).await;
    accept_put(&radicale, "/me/work/abc.ics").await;

    let body = json!({ "title": "New", "location": "", "start": "2026-12-10T10:00", "end": "2026-12-10T11:15" });
    let (status, saved) = send(
        &app,
        write("PATCH", "/api/events/work/abc.ics", &cookie, Some("\"client\""), body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        saved,
        json!({ "calendar": "work", "resource": "abc.ics", "uid": "u1", "etag": "\"new\"" })
    );
    assert_snapshot("edit_event", &normalize_ics(&puts(&radicale).await[0], &[]));
}

#[tokio::test]
async fn moves_an_event_to_another_calendar() {
    let (app, radicale, cookie) = signed_in().await;
    serve(&radicale, "/me/work/abc.ics", EVENT).await;
    accept_put(&radicale, "/me/work/abc.ics").await;
    Mock::given(method("MOVE"))
        .and(path("/me/work/abc.ics"))
        .and(has_header(
            "Destination",
            format!("{}/me/home/abc.ics", radicale.uri()).as_str(),
        ))
        .and(has_header("Overwrite", "F"))
        .and(has_header("If-Match", "\"new\""))
        .respond_with(ResponseTemplate::new(201))
        .expect(1)
        .mount(&radicale)
        .await;

    let (status, saved) = send(
        &app,
        write(
            "PATCH",
            "/api/events/work/abc.ics",
            &cookie,
            Some("\"client\""),
            json!({ "calendar": "home" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        saved,
        json!({ "calendar": "home", "resource": "abc.ics", "uid": "u1", "etag": null })
    );
    assert_snapshot("move_event", &normalize_ics(&puts(&radicale).await[0], &[]));
}

#[tokio::test]
async fn retimes_a_series_by_moving_one_occurrence() {
    let (app, radicale, cookie) = signed_in().await;
    serve(&radicale, "/me/work/s.ics", SERIES).await;
    accept_put(&radicale, "/me/work/s.ics").await;
    // The series starts 2 Dec 09:00 Auckland (20:00Z). Editing the 10 Dec occurrence
    // to 10:00-11:00 moves every occurrence an hour later.
    let body = json!({
        "start": "2026-12-10T10:00", "end": "2026-12-10T11:00", "occurrence": "2026-12-10T09:00:00"
    });
    let (status, saved) = send(
        &app,
        write("PATCH", "/api/events/work/s.ics", &cookie, Some("\"client\""), body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let ics = puts(&radicale).await[0].replace("\r\n ", "");
    assert!(ics.contains("DTSTART;TZID=Pacific/Auckland:20261202T100000"), "{ics}");
    assert!(ics.contains("DTEND;TZID=Pacific/Auckland:20261202T110000"), "{ics}");
    assert!(ics.contains("RRULE:FREQ=DAILY"), "{ics}");
}

#[tokio::test]
async fn refuses_to_retime_a_series_between_all_day_and_timed() {
    let (app, radicale, cookie) = signed_in().await;
    serve(&radicale, "/me/work/s.ics", SERIES).await;
    let body = json!({ "start": "2026-12-10", "end": "2026-12-11" });
    let (status, err) = send(
        &app,
        write("PATCH", "/api/events/work/s.ics", &cookie, Some("\"client\""), body),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        err,
        json!({ "error": "a repeating event can't change between all-day and timed" })
    );
    assert!(puts(&radicale).await.is_empty());
}

#[tokio::test]
async fn deletes_with_the_clients_etag() {
    let (app, radicale, cookie) = signed_in().await;
    for at in ["/me/work/abc.ics", "/me/tasks/t1.ics"] {
        Mock::given(method("DELETE"))
            .and(path(at))
            .and(has_header("If-Match", "\"client\""))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&radicale)
            .await;
    }
    for uri in ["/api/events/work/abc.ics", "/api/todos/tasks/t1.ics"] {
        let req = write("DELETE", uri, &cookie, Some("\"client\""), Value::Null);
        assert_eq!(send(&app, req).await.0, StatusCode::NO_CONTENT, "{uri}");
    }
}

#[tokio::test]
async fn conflicts_and_missing_items() {
    let (app, radicale, cookie) = signed_in().await;
    serve(&radicale, "/me/work/abc.ics", EVENT).await;
    Mock::given(method("PUT"))
        .and(path("/me/work/abc.ics"))
        .respond_with(ResponseTemplate::new(412))
        .mount(&radicale)
        .await;

    let req = write(
        "PATCH",
        "/api/events/work/abc.ics",
        &cookie,
        Some("\"stale\""),
        json!({ "title": "x" }),
    );
    assert_eq!(
        send(&app, req).await,
        (
            StatusCode::CONFLICT,
            json!({ "error": "the item was changed elsewhere; reload and try again" })
        )
    );

    let req = write(
        "PATCH",
        "/api/events/work/gone.ics",
        &cookie,
        Some("\"client\""),
        json!({ "title": "x" }),
    );
    assert_eq!(
        send(&app, req).await,
        (StatusCode::NOT_FOUND, json!({ "error": "not found" }))
    );
}

// ---- sharing ----

#[tokio::test]
async fn shares_and_unshares_an_event() {
    let (app, radicale, cookie) = signed_in().await;
    serve(&radicale, "/me/work/abc.ics", EVENT).await;
    Mock::given(method("PUT"))
        .and(path("/me/work/abc.ics"))
        .respond_with(ResponseTemplate::new(204).insert_header("ETag", "\"new\""))
        .expect(2)
        .mount(&radicale)
        .await;

    let req = write(
        "POST",
        "/api/events/work/abc.ics/share",
        &cookie,
        Some("\"client\""),
        json!({}),
    );
    let (status, shared) = send(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{shared}");
    let url = shared["url"].as_str().unwrap();
    let token = url.strip_prefix("/e/work/abc/").unwrap();
    assert!(token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(
        shared,
        json!({ "calendar": "work", "resource": "abc.ics", "uid": "u1", "etag": "\"new\"", "url": url })
    );

    let req = write(
        "DELETE",
        "/api/events/work/abc.ics/share",
        &cookie,
        Some("\"client\""),
        Value::Null,
    );
    let (status, saved) = send(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        saved,
        json!({ "calendar": "work", "resource": "abc.ics", "uid": "u1", "etag": "\"new\"" })
    );

    let bodies = puts(&radicale).await;
    assert_snapshot("share_event", &normalize_ics(&bodies[0], &[token]));
    assert_snapshot("unshare_event", &normalize_ics(&bodies[1], &[]));
}

#[tokio::test]
async fn sharing_again_keeps_the_link() {
    let (app, radicale, cookie) = signed_in().await;
    let shared = EVENT.replace(
        "SEQUENCE:2\r\n",
        &format!("SEQUENCE:2\r\nX-CALENDAR-SHARE-TOKEN:{TOKEN}\r\n"),
    );
    serve(&radicale, "/me/work/abc.ics", &shared).await;
    accept_put(&radicale, "/me/work/abc.ics").await;
    let req = write(
        "POST",
        "/api/events/work/abc.ics/share",
        &cookie,
        Some("\"client\""),
        json!({}),
    );
    let (status, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["url"], format!("/e/work/abc/{TOKEN}"));
}

#[tokio::test]
async fn only_events_can_be_shared() {
    let (app, radicale, cookie) = signed_in().await;
    serve(&radicale, "/me/tasks/t1.ics", TODO).await;
    let req = write(
        "POST",
        "/api/events/tasks/t1.ics/share",
        &cookie,
        Some("\"client\""),
        json!({}),
    );
    assert_eq!(
        send(&app, req).await,
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "this item has no event to share" })
        )
    );
    assert!(puts(&radicale).await.is_empty());
}

// ---- tasks ----

#[tokio::test]
async fn creates_a_task() {
    let (app, radicale, cookie) = signed_in().await;
    Mock::given(method("PUT"))
        .and(path_regex(r"^/me/tasks/[0-9a-f-]{36}\.ics$"))
        .and(has_header("If-None-Match", "*"))
        .respond_with(ResponseTemplate::new(201).insert_header("ETag", "\"t-new\""))
        .expect(2)
        .mount(&radicale)
        .await;

    let mut uids = Vec::new();
    for body in [
        json!({ "title": "Pay rent", "due": "2026-12-03", "priority": 1 }),
        json!({ "title": "Call", "due": "2026-12-03T15:00", "description": "notes" }),
    ] {
        let (status, saved) = send(&app, write("POST", "/api/todos/tasks", &cookie, None, body)).await;
        assert_eq!(status, StatusCode::CREATED, "{saved}");
        let uid = saved["uid"].as_str().unwrap().to_owned();
        assert_eq!(
            saved,
            json!({ "calendar": "tasks", "resource": format!("{uid}.ics"), "uid": uid, "etag": "\"t-new\"" })
        );
        uids.push(uid);
    }
    let bodies = puts(&radicale).await;
    assert_snapshot("create_todo_date", &normalize_ics(&bodies[0], &[&uids[0]]));
    assert_snapshot("create_todo_timed", &normalize_ics(&bodies[1], &[&uids[1]]));

    let (status, err) = send(
        &app,
        write("POST", "/api/todos/tasks", &cookie, None, json!({ "title": " " })),
    )
    .await;
    assert_eq!(
        (status, err),
        (StatusCode::BAD_REQUEST, json!({ "error": "a task needs a title" }))
    );
}

#[tokio::test]
async fn edits_a_task() {
    let (app, radicale, cookie) = signed_in().await;
    serve(&radicale, "/me/tasks/t1.ics", TODO).await;
    accept_put(&radicale, "/me/tasks/t1.ics").await;
    let body = json!({ "title": "Pay rent!", "due": "2026-12-04T17:00", "priority": 0, "description": "bank" });
    let (status, saved) = send(
        &app,
        write("PATCH", "/api/todos/tasks/t1.ics", &cookie, Some("\"client\""), body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        saved,
        json!({ "calendar": "tasks", "resource": "t1.ics", "uid": "t1", "etag": "\"new\"" })
    );
    assert_snapshot("edit_todo", &normalize_ics(&puts(&radicale).await[0], &[]));
}

#[tokio::test]
async fn completes_reopens_and_advances_tasks() {
    for (name, fixture, done, expected) in [
        (
            "complete_todo",
            TODO,
            true,
            json!({ "result": "completed", "next_due": null }),
        ),
        (
            "reopen_todo",
            DONE_TODO,
            false,
            json!({ "result": "reopened", "next_due": null }),
        ),
        (
            "advance_todo",
            REPEATING_TODO,
            true,
            json!({ "result": "advanced", "next_due": "2026-12-05" }),
        ),
    ] {
        let (app, radicale, cookie) = signed_in().await;
        serve(&radicale, "/me/tasks/t1.ics", fixture).await;
        accept_put(&radicale, "/me/tasks/t1.ics").await;
        let (status, body) = send(
            &app,
            write(
                "POST",
                "/api/todos/tasks/t1.ics/complete",
                &cookie,
                Some("\"client\""),
                json!({ "done": done }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{name}: {body}");
        let mut want = json!({ "calendar": "tasks", "resource": "t1.ics", "uid": "t1", "etag": "\"new\"" });
        want.as_object_mut()
            .unwrap()
            .extend(expected.as_object().unwrap().clone());
        assert_eq!(body, want, "{name}");
        assert_snapshot(name, &normalize_ics(&puts(&radicale).await[0], &[]));
    }
}
