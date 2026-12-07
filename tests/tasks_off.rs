//! With `tasks = false` nothing about tasks is reachable: task lists are hidden,
//! the task routes are gone and the UI is told to hide them.

mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use calendar::{config::Config, state::AppState};
use common::{json_req, login, mock_oidc, mock_radicale, multistatus, send, ALLOWED_SUB, CLIENT_ID};
use serde_json::json;
use wiremock::{
    Mock,
    matchers::{header, method, path},
};

async fn app_with(tasks: &str) -> (axum::Router, String) {
    let oidc = mock_oidc().await;
    let radicale = mock_radicale().await;
    Mock::given(method("PROPFIND"))
        .and(path("/me/"))
        .and(header("Depth", "1"))
        .respond_with(multistatus(
            r##"
            <response><href>/me/work/</href><propstat><prop>
                <resourcetype><collection/><C:calendar/></resourcetype>
                <displayname>Work</displayname>
                <C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>
            <response><href>/me/tasks/</href><propstat><prop>
                <resourcetype><collection/><C:calendar/></resourcetype>
                <displayname>Tasks</displayname>
                <C:supported-calendar-component-set><C:comp name="VTODO"/></C:supported-calendar-component-set>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>
            <response><href>/me/both/</href><propstat><prop>
                <resourcetype><collection/><C:calendar/></resourcetype>
                <displayname>Both</displayname>
                <C:supported-calendar-component-set><C:comp name="VEVENT"/><C:comp name="VTODO"/></C:supported-calendar-component-set>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>
            "##,
        ))
        .mount(&radicale)
        .await;
    let toml = format!(
        r#"
        {tasks}
        public_url = "http://localhost:8080/"
        timezone = "Pacific/Auckland"
        [radicale]
        url = "{}"
        username = "me"
        password = "pw"
        [oidc]
        issuer = "{}"
        client_id = "{CLIENT_ID}"
        client_secret = "secret"
        allowed_subject = "{ALLOWED_SUB}"
        "#,
        radicale.uri(),
        oidc.uri()
    );
    let state = AppState::new(&Config::from_parts(&toml, []).unwrap())
        .await
        .unwrap();
    let app = calendar::app(state);
    let (status, cookie) = login(&app, &oidc, ALLOWED_SUB).await;
    assert_eq!(status, 303);
    // Keep the mock servers alive for the test's duration.
    std::mem::forget((oidc, radicale));
    (app, cookie.unwrap())
}

#[tokio::test]
async fn tasks_off_hides_task_lists_and_routes() {
    let (app, cookie) = app_with("tasks = false").await;

    let (status, me) = send(&app, json_req("GET", "/api/me", &cookie).body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["tasks"], false);

    let (_, cals) = send(&app, json_req("GET", "/api/calendars", &cookie).body(Body::empty()).unwrap()).await;
    let ids: Vec<_> = cals.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["both", "work"]);
    assert!(cals.as_array().unwrap().iter().all(|c| c["components"] == json!(["event"])));

    let (status, todos) = send(&app, json_req("GET", "/api/todos", &cookie).body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(todos.is_null());

    let create = Request::builder()
        .method("POST")
        .uri("/api/todos/work")
        .header("X-Requested-With", "fetch")
        .header("content-type", "application/json")
        .header("cookie", &cookie)
        .body(Body::from(r#"{"title":"x"}"#))
        .unwrap();
    assert_eq!(send(&app, create).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn tasks_are_on_by_default() {
    let (app, cookie) = app_with("").await;
    let (_, me) = send(&app, json_req("GET", "/api/me", &cookie).body(Body::empty()).unwrap()).await;
    assert_eq!(me["tasks"], true);
    let (_, cals) = send(&app, json_req("GET", "/api/calendars", &cookie).body(Body::empty()).unwrap()).await;
    assert_eq!(cals.as_array().unwrap().len(), 3);
}
