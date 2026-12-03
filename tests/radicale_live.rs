//! Against a real Radicale seeded by `dev/seed.sh` plus the sample data in
//! `dev/sample-data.sh`. Run with: `cargo test --test radicale_live -- --ignored`
//! (RADICALE_URL defaults to http://127.0.0.1:5232/, user dev/dev).

use calendar::{
    caldav::{CalDavClient, ComponentKind as Component},
    events, ical,
    model::{Local, ObjectRef, Range},
    todos,
};
use chrono::Utc;
use chrono_tz::Pacific::Auckland;

fn client() -> CalDavClient {
    let url = std::env::var("RADICALE_URL").unwrap_or_else(|_| "http://127.0.0.1:5232/".into());
    CalDavClient::new(url.parse().unwrap(), "dev".into(), "dev".into(), calendar::caldav::HostPolicy::Any).unwrap()
}

fn range(a: &str, b: &str) -> Range {
    Range {
        start: Local::parse(a).unwrap().instant(Auckland),
        end: Local::parse(b).unwrap().instant(Auckland),
    }
}

#[tokio::test]
#[ignore = "needs a running, seeded Radicale"]
async fn reads_seeded_data() {
    let c = client();
    let cals = c.list_calendars().await.unwrap();
    let names: Vec<_> = cals
        .iter()
        .map(|c| (c.id.as_str(), c.components.clone()))
        .collect();
    assert_eq!(
        names,
        [
            ("personal", vec![Component::Event]),
            ("tasks", vec![Component::Todo]),
            ("work", vec![Component::Event]),
        ]
    );
    assert_eq!(cals[0].color.as_deref(), Some("#3b82f6"));

    // Week of Mon 30 Nov 2026.
    let r = range("2026-11-30", "2026-12-07");
    let padded = r.padded(chrono::TimeDelta::days(2), chrono::TimeDelta::days(2));
    let objs = c
        .query(
            "personal",
            Component::Event,
            Some((
                padded.start.with_timezone(&Utc),
                padded.end.with_timezone(&Utc),
            )),
        )
        .await
        .unwrap();
    let mut occ = Vec::new();
    for o in &objs {
        let cal = ical::parse_calendar(&o.data).unwrap();
        occ.extend(events::occurrences(
            &cal,
            ObjectRef {
                calendar: "personal",
                resource: &o.resource,
                etag: o.etag.as_deref(),
            },
            Auckland,
            &r,
        ));
    }
    occ.sort_by_key(|o| o.sort_key);
    let got: Vec<String> = occ
        .iter()
        .map(|o| {
            format!(
                "{} {}",
                serde_json::to_value(o.start).unwrap().as_str().unwrap(),
                o.title
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            "2026-11-30T09:00:00 Standup",
            "2026-12-02T14:00:00 Standup (moved)",
            "2026-12-04T09:00:00 Call with NY office",
            "2026-12-04T09:00:00 Standup",
        ]
    );
    assert!(occ.iter().all(|o| o.etag.is_some()));

    let objs = c.query("tasks", Component::Todo, None).await.unwrap();
    let mut ts = Vec::new();
    for o in &objs {
        let cal = ical::parse_calendar(&o.data).unwrap();
        ts.extend(todos::todos(
            &cal,
            ObjectRef {
                calendar: "tasks",
                resource: &o.resource,
                etag: o.etag.as_deref(),
            },
            Auckland,
        ));
    }
    ts.sort_by(|a, b| todos::compare(a, b, Auckland));
    let titles: Vec<_> = ts.iter().map(|t| (t.title.as_str(), t.is_open())).collect();
    assert_eq!(
        titles,
        [
            ("Review PR", true),
            ("Pay rent", true),
            ("Buy milk", true),
            ("File taxes", false)
        ]
    );
}

mod common;

/// The whole write path over HTTP: login, create, list, reschedule, a stale
/// write (409), move to another calendar, delete.
#[tokio::test]
#[ignore = "needs a running, seeded Radicale"]
async fn event_lifecycle_over_http() {
    use axum::{
        body::Body,
        http::{Request, StatusCode, header},
    };
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    let url = std::env::var("RADICALE_URL").unwrap_or_else(|_| "http://127.0.0.1:5232/".into());
    let oidc = common::mock_oidc().await;
    let state = calendar::state::AppState::new(&common::config(&oidc.uri(), &url, "dev", "dev"))
        .await
        .unwrap();
    let app = calendar::app(state);
    let (_, cookie) = common::login(&app, &oidc, common::ALLOWED_SUB).await;
    let cookie = cookie.unwrap();

    let call = |m: &str, uri: String, etag: Option<String>, body: Option<Value>| {
        let mut req = Request::builder()
            .method(m)
            .uri(uri)
            .header(header::COOKIE, &cookie)
            .header("X-Requested-With", "t")
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(e) = etag {
            req = req.header(header::IF_MATCH, e);
        }
        let req = req
            .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
            .unwrap();
        let app = app.clone();
        async move {
            let res = app.oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };
    let find = |list: &Value, uid: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|o| o["uid"] == uid)
            .cloned()
    };

    // Create.
    let (status, saved) = call(
        "POST",
        "/api/events/personal".into(),
        None,
        Some(json!({ "title": "Live test", "location": "Here", "start": "2026-12-09T08:30", "end": "2026-12-09T09:30" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let uid = saved["uid"].as_str().unwrap().to_owned();
    let resource = saved["resource"].as_str().unwrap().to_owned();

    // It shows up, in the right place and time.
    let week = "/api/events?start=2026-12-07&end=2026-12-14".to_string();
    let (_, list) = call("GET", week.clone(), None, None).await;
    let occ = find(&list, &uid).expect("created event is listed");
    assert_eq!(occ["start"], "2026-12-09T08:30:00");
    assert_eq!(occ["location"], "Here");
    let first_etag = occ["etag"].as_str().unwrap().to_owned();

    // Reschedule it with the current ETag.
    let (status, saved) = call(
        "PATCH",
        format!("/api/events/personal/{resource}"),
        Some(first_etag.clone()),
        Some(json!({ "title": "Live test (moved)", "location": "", "start": "2026-12-10", "end": "2026-12-11" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let (_, list) = call("GET", week.clone(), None, None).await;
    let occ = find(&list, &uid).unwrap();
    assert_eq!(
        (
            occ["title"].as_str(),
            occ["start"].as_str(),
            occ["all_day"].as_bool()
        ),
        (Some("Live test (moved)"), Some("2026-12-10"), Some(true))
    );
    assert_eq!(
        occ["location"],
        Value::Null,
        "empty string clears the location"
    );

    // A write based on the old ETag is refused.
    let (status, err) = call(
        "PATCH",
        format!("/api/events/personal/{resource}"),
        Some(first_etag.clone()),
        Some(json!({ "title": "stale" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");

    // Move to the Work calendar.
    let etag = occ["etag"].as_str().unwrap().to_owned();
    let (status, saved) = call(
        "PATCH",
        format!("/api/events/personal/{resource}"),
        Some(etag),
        Some(json!({ "calendar": "work" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["calendar"], "work");
    let (_, list) = call("GET", week.clone(), None, None).await;
    let occ = find(&list, &uid).unwrap();
    assert_eq!(occ["calendar"], "work");

    // Delete: a stale ETag is refused, the current one works.
    let (status, _) = call(
        "DELETE",
        format!("/api/events/work/{resource}"),
        Some(first_etag),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        "DELETE",
        format!("/api/events/work/{resource}"),
        Some(occ["etag"].as_str().unwrap().into()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = call("GET", week, None, None).await;
    assert!(find(&list, &uid).is_none());
}

async fn http(
    app: &axum::Router,
    cookie: &str,
    method: &str,
    uri: &str,
    etag: Option<&str>,
    body: Option<serde_json::Value>,
) -> (axum::http::StatusCode, serde_json::Value) {
    use axum::{body::Body, http::Request, http::header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header("X-Requested-With", "t")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(e) = etag {
        req = req.header(header::IF_MATCH, e);
    }
    let req = req
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

/// Tasks over HTTP: create, complete, reopen, a repeating task advancing, delete.
#[tokio::test]
#[ignore = "needs a running, seeded Radicale"]
async fn task_lifecycle_over_http() {
    use axum::http::StatusCode;
    use serde_json::{Value, json};

    let url = std::env::var("RADICALE_URL").unwrap_or_else(|_| "http://127.0.0.1:5232/".into());
    let oidc = common::mock_oidc().await;
    let state = calendar::state::AppState::new(&common::config(&oidc.uri(), &url, "dev", "dev"))
        .await
        .unwrap();
    let app = calendar::app(state);
    let cookie = common::login(&app, &oidc, common::ALLOWED_SUB)
        .await
        .1
        .unwrap();
    let find = |list: &Value, uid: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|t| t["uid"] == uid)
            .cloned()
            .unwrap()
    };

    // A one-off task.
    let (status, saved) = http(
        &app,
        &cookie,
        "POST",
        "/api/todos/tasks",
        None,
        Some(json!({ "title": "Live task", "due": "2026-12-04", "priority": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let (uid, res) = (
        saved["uid"].as_str().unwrap().to_owned(),
        saved["resource"].as_str().unwrap().to_owned(),
    );
    let (_, list) = http(
        &app,
        &cookie,
        "GET",
        "/api/todos?calendars=tasks",
        None,
        None,
    )
    .await;
    let t = find(&list, &uid);
    assert_eq!(
        (t["due"].as_str(), t["priority"].as_u64()),
        (Some("2026-12-04"), Some(1))
    );

    // Complete it: gone from the open list, shown as completed in "all".
    let (status, done) = http(
        &app,
        &cookie,
        "POST",
        &format!("/api/todos/tasks/{res}/complete"),
        t["etag"].as_str(),
        Some(json!({ "done": true })),
    )
    .await;
    assert_eq!(
        (status, done["result"].as_str()),
        (StatusCode::OK, Some("completed")),
        "{done}"
    );
    let (_, open) = http(
        &app,
        &cookie,
        "GET",
        "/api/todos?calendars=tasks",
        None,
        None,
    )
    .await;
    assert!(open.as_array().unwrap().iter().all(|t| t["uid"] != uid));
    let (_, all) = http(
        &app,
        &cookie,
        "GET",
        "/api/todos?calendars=tasks&status=all",
        None,
        None,
    )
    .await;
    let t = find(&all, &uid);
    assert_eq!(t["status"], "COMPLETED");

    // Reopen, edit, delete.
    let (status, _) = http(
        &app,
        &cookie,
        "POST",
        &format!("/api/todos/tasks/{res}/complete"),
        t["etag"].as_str(),
        Some(json!({ "done": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, open) = http(
        &app,
        &cookie,
        "GET",
        "/api/todos?calendars=tasks",
        None,
        None,
    )
    .await;
    let t = find(&open, &uid);
    let (status, _) = http(
        &app,
        &cookie,
        "PATCH",
        &format!("/api/todos/tasks/{res}"),
        t["etag"].as_str(),
        Some(json!({ "due": "", "priority": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, open) = http(
        &app,
        &cookie,
        "GET",
        "/api/todos?calendars=tasks",
        None,
        None,
    )
    .await;
    let t = find(&open, &uid);
    assert_eq!(
        (t["due"].clone(), t["priority"].clone()),
        (Value::Null, Value::Null)
    );
    let (status, _) = http(
        &app,
        &cookie,
        "DELETE",
        &format!("/api/todos/tasks/{res}"),
        t["etag"].as_str(),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // A repeating task advances instead of closing.
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//test//EN\r\nBEGIN:VTODO\r\nUID:live-repeat\r\nDTSTAMP:20261101T000000Z\r\nSUMMARY:Water plants\r\nDUE;VALUE=DATE:20261202\r\nRRULE:FREQ=WEEKLY;BYDAY=WE,SA\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
    let client = client();
    client
        .put_object(
            "tasks",
            "live-repeat.ics",
            ics.into(),
            calendar::caldav::Precondition::IfNoneMatch,
        )
        .await
        .unwrap();
    let (_, open) = http(
        &app,
        &cookie,
        "GET",
        "/api/todos?calendars=tasks",
        None,
        None,
    )
    .await;
    let t = find(&open, "live-repeat");
    assert_eq!(t["recurring"], true);
    let (_, done) = http(
        &app,
        &cookie,
        "POST",
        "/api/todos/tasks/live-repeat.ics/complete",
        t["etag"].as_str(),
        Some(json!({ "done": true })),
    )
    .await;
    assert_eq!(
        (done["result"].as_str(), done["next_due"].as_str()),
        (Some("advanced"), Some("2026-12-05")),
        "{done}"
    );
    let (_, open) = http(
        &app,
        &cookie,
        "GET",
        "/api/todos?calendars=tasks",
        None,
        None,
    )
    .await;
    let t = find(&open, "live-repeat");
    assert_eq!(
        (t["due"].as_str(), t["status"].as_str()),
        (Some("2026-12-05"), Some("NEEDS-ACTION"))
    );
    http(
        &app,
        &cookie,
        "DELETE",
        "/api/todos/tasks/live-repeat.ics",
        t["etag"].as_str(),
        None,
    )
    .await;
}
