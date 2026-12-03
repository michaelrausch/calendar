mod common;

use calendar::caldav::ComponentKind as Component;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{basic_auth, header, method, path},
};

/// A Radicale-shaped server: principal at /me/, calendars directly under it.
/// A strict Radicale: checks auth and depth, and serves two calendars.
async fn radicale_with_calendars() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("PROPFIND"))
        .and(path("/"))
        .and(header("Depth", "0"))
        .and(basic_auth("me", "pw"))
        .respond_with(common::multistatus(
            r#"<response><href>/</href><propstat><prop><current-user-principal><href>/me/</href></current-user-principal></prop><status>HTTP/1.1 200 OK</status></propstat></response>"#,
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PROPFIND"))
        .and(path("/me/"))
        .and(header("Depth", "0"))
        .respond_with(common::multistatus(
            r#"<response><href>/me/</href><propstat><prop><C:calendar-home-set><href>/me/</href></C:calendar-home-set></prop><status>HTTP/1.1 200 OK</status></propstat></response>"#,
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PROPFIND"))
        .and(path("/me/"))
        .and(header("Depth", "1"))
        .respond_with(common::multistatus(
            r##"
            <response><href>/me/</href><propstat><prop><resourcetype><collection/><principal/></resourcetype></prop><status>HTTP/1.1 200 OK</status></propstat></response>
            <response><href>/me/b2c3/</href><propstat><prop>
                <resourcetype><collection/><C:calendar/></resourcetype>
                <displayname>Work</displayname>
                <ICAL:calendar-color>#3366FFFF</ICAL:calendar-color>
                <CS:getctag>"ctag-2"</CS:getctag>
                <C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>
            <response><href>/me/a1b2/</href><propstat><prop>
                <resourcetype><collection/><C:calendar/></resourcetype>
                <displayname>Tasks</displayname>
                <C:supported-calendar-component-set><C:comp name="VTODO"/></C:supported-calendar-component-set>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>
            <response><href>/me/legacy/</href><propstat><prop>
                <resourcetype><collection/><C:calendar/></resourcetype>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>
            <response><href>/me/contacts/</href><propstat><prop>
                <resourcetype><collection/><CR:addressbook xmlns:CR="urn:ietf:params:xml:ns:carddav"/></resourcetype>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>
            "##,
        ))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn discovers_and_lists_calendars() {
    let radicale = radicale_with_calendars().await;
    let oidc = common::mock_oidc().await;
    let state = common::owner_state(&oidc.uri(), &radicale.uri()).await;

    let cals = state.caldav.list_calendars().await.unwrap();
    // Listing twice must not repeat discovery (mocks expect exactly one call).
    state.caldav.list_calendars().await.unwrap();

    let summary: Vec<_> = cals
        .iter()
        .map(|c| (c.id.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(
        summary,
        [("legacy", "legacy"), ("a1b2", "Tasks"), ("b2c3", "Work")]
    );

    let work = &cals[2];
    assert_eq!(work.color.as_deref(), Some("#3366ff"));
    assert_eq!(work.ctag.as_deref(), Some("\"ctag-2\""));
    assert_eq!(work.components, [Component::Event]);
    assert_eq!(cals[1].components, [Component::Todo]);
    assert_eq!(
        cals[0].components,
        [Component::Event, Component::Todo],
        "no component set means both"
    );
}

#[tokio::test]
async fn reports_auth_failures_from_radicale() {
    let radicale = MockServer::start().await;
    Mock::given(method("PROPFIND"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&radicale)
        .await;
    let oidc = common::mock_oidc().await;
    let state = common::owner_state(&oidc.uri(), &radicale.uri()).await;

    let err = state.caldav.list_calendars().await.unwrap_err();
    assert!(err.to_string().contains("401"), "{err}");
}

#[tokio::test]
async fn queries_events_with_time_range() {
    use calendar::{
        events,
        ical::parse_calendar,
        model::{Local, ObjectRef, Range},
    };
    use chrono::TimeZone;
    use wiremock::matchers::body_string_contains;

    let radicale = radicale_with_calendars().await;
    Mock::given(method("REPORT"))
        .and(path("/me/b2c3/"))
        .and(header("Depth", "1"))
        .and(body_string_contains(r#"<c:comp-filter name="VEVENT"><c:time-range start="20261130T000000Z" end="20261207T000000Z"/>"#))
        .respond_with(common::multistatus(
            r#"<response><href>/me/b2c3/ev%201.ics</href><propstat><prop>
                <getetag>"etag-1"</getetag>
                <C:calendar-data>BEGIN:VCALENDAR&#13;
VERSION:2.0&#13;
BEGIN:VEVENT&#13;
UID:ev1&#13;
SUMMARY:Tom &amp; Jerry &lt;3&#13;
DTSTART:20261202T010000Z&#13;
DTEND:20261202T020000Z&#13;
END:VEVENT&#13;
END:VCALENDAR&#13;
</C:calendar-data>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>"#,
        ))
        .expect(1)
        .mount(&radicale)
        .await;
    let oidc = common::mock_oidc().await;
    let state = common::owner_state(&oidc.uri(), &radicale.uri()).await;

    let utc = |d| chrono::Utc.with_ymd_and_hms(2026, 11, d, 0, 0, 0).unwrap();
    let range = (utc(30), utc(30) + chrono::TimeDelta::days(7));
    let objs = state
        .caldav
        .query("b2c3", Component::Event, Some(range))
        .await
        .unwrap();
    assert_eq!(objs.len(), 1);
    assert_eq!(objs[0].resource, "ev%201.ics");
    assert_eq!(objs[0].etag.as_deref(), Some("\"etag-1\""));

    let cal = parse_calendar(&objs[0].data).unwrap();
    let tz = chrono_tz::Pacific::Auckland;
    let r = Range {
        start: Local::parse("2026-12-01").unwrap().instant(tz),
        end: Local::parse("2026-12-08").unwrap().instant(tz),
    };
    let obj = ObjectRef {
        calendar: "b2c3",
        resource: &objs[0].resource,
        etag: objs[0].etag.as_deref(),
    };
    let occ = events::occurrences(&cal, obj, tz, &r);
    assert_eq!(occ[0].title, "Tom & Jerry <3");
}

#[tokio::test]
async fn rejects_path_tricks_in_calendar_ids() {
    let radicale = radicale_with_calendars().await;
    let oidc = common::mock_oidc().await;
    let state = common::owner_state(&oidc.uri(), &radicale.uri()).await;
    for bad in ["", ".", "..", "../other", "a/b", "a?x", "a#b"] {
        assert!(state.caldav.calendar_url(bad).await.is_err(), "{bad:?}");
    }
    assert_eq!(
        state.caldav.calendar_url("b2c3").await.unwrap().path(),
        "/me/b2c3/"
    );
}
