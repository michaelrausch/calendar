//! A small CalDAV client for Radicale, using one fixed service account.

pub mod xml;

use chrono::{DateTime, Utc};
use reqwest::{Method, StatusCode, header};
use serde::Serialize;
use tokio::sync::OnceCell;
use url::Url;

use self::xml::{APPLE_ICAL, CALDAV, CALSERVER, DAV, DavResponse};
use crate::ical::time::format_utc;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("request to calendar server failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("calendar server returned {status} for {method} {url}")]
    Status {
        method: Method,
        url: Url,
        status: StatusCode,
    },
    #[error("calendar server sent invalid XML: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("unexpected response from calendar server: {0}")]
    Protocol(String),
    #[error("precondition failed")]
    PreconditionFailed,
    #[error("not found")]
    NotFound,
}

/// Which kind of item a calendar holds (or a query asks for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ComponentKind {
    Event,
    Todo,
}

impl ComponentKind {
    /// The iCalendar component name, e.g. `VEVENT`.
    pub fn ical_name(self) -> &'static str {
        match self {
            ComponentKind::Event => "VEVENT",
            ComponentKind::Todo => "VTODO",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Calendar {
    /// Last path segment of the collection; stable and URL-safe.
    pub id: String,
    #[serde(skip)]
    pub url: Url,
    pub name: String,
    pub color: Option<String>,
    pub description: Option<String>,
    pub components: Vec<ComponentKind>,
    pub ctag: Option<String>,
}

/// One `.ics` resource in a calendar collection.
#[derive(Debug, Clone)]
pub struct CalendarObject {
    /// File name within the collection, e.g. `abc-123.ics`.
    pub resource: String,
    pub etag: Option<String>,
    pub data: String,
}

pub struct CalDavClient {
    http: reqwest::Client,
    base: Url,
    username: String,
    password: String,
    home: OnceCell<Url>,
    /// When false, task lists are hidden and never queried.
    tasks: bool,
}

const PROPFIND: &[u8] = b"PROPFIND";
const REPORT: &[u8] = b"REPORT";

const PRINCIPAL_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:current-user-principal/></d:prop></d:propfind>"#;

const HOME_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-home-set/></d:prop></d:propfind>"#;

const CALENDARS_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:i="http://apple.com/ns/ical/">
  <d:prop>
    <d:resourcetype/>
    <d:displayname/>
    <i:calendar-color/>
    <c:calendar-description/>
    <c:supported-calendar-component-set/>
    <cs:getctag/>
  </d:prop>
</d:propfind>"#;

impl CalDavClient {
    pub fn new(base: Url, username: String, password: String) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("calendar-webui/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Self {
            http,
            base,
            username,
            password,
            home: OnceCell::new(),
            tasks: true,
        })
    }

    /// Turn tasks off: task lists are left out of [`Self::list_calendars`] and never queried.
    pub fn with_tasks(mut self, enabled: bool) -> Self {
        self.tasks = enabled;
        self
    }

    /// The calendar home collection, discovered once and cached.
    pub async fn calendar_home(&self) -> Result<&Url, Error> {
        self.home.get_or_try_init(|| self.discover_home()).await
    }

    async fn discover_home(&self) -> Result<Url, Error> {
        let principal = self
            .propfind(&self.base, 0, PRINCIPAL_BODY)
            .await?
            .iter()
            .find_map(|r| {
                r.prop(DAV, "current-user-principal")?
                    .href()
                    .map(str::to_owned)
            });
        let principal = match principal {
            Some(href) => self.resolve(&href)?,
            // Fall back to Radicale's layout: /<user>/
            None => self.resolve(&format!("{}/", self.username))?,
        };

        let home = self
            .propfind(&principal, 0, HOME_BODY)
            .await?
            .iter()
            .find_map(|r| {
                r.prop(CALDAV, "calendar-home-set")?
                    .href()
                    .map(str::to_owned)
            });
        // iCloud answers with an absolute URL on a sharded host (`pNN-caldav.icloud.com`).
        let home = match home {
            Some(href) => self.resolve_in(&principal, &href)?,
            None => principal,
        };
        tracing::info!(%home, "discovered calendar home");
        Ok(home)
    }

    pub async fn list_calendars(&self) -> Result<Vec<Calendar>, Error> {
        let home = self.calendar_home().await?.clone();
        let responses = self.propfind(&home, 1, CALENDARS_BODY).await?;
        let mut calendars = Vec::new();
        for r in &responses {
            let is_calendar = r
                .prop(DAV, "resourcetype")
                .is_some_and(|t| t.child(CALDAV, "calendar").is_some());
            if !is_calendar {
                continue;
            }
            let mut calendar = self.calendar_from_response(&home, r)?;
            if !self.tasks {
                calendar.components.retain(|c| *c != ComponentKind::Todo);
                if calendar.components.is_empty() {
                    continue;
                }
            }
            calendars.push(calendar);
        }
        calendars.sort_by_key(|c| c.name.to_lowercase());
        Ok(calendars)
    }

    fn calendar_from_response(&self, home: &Url, r: &DavResponse) -> Result<Calendar, Error> {
        let url = self.resolve_in(home, &r.href)?;
        let id = url
            .path_segments()
            .and_then(|mut s| s.rfind(|seg| !seg.is_empty()))
            .ok_or_else(|| Error::Protocol(format!("calendar href without a name: {}", r.href)))?
            .to_owned();

        // Per RFC 4791, an absent component set means every component type is allowed.
        let components = match r.prop(CALDAV, "supported-calendar-component-set") {
            Some(set) => set
                .children_named(CALDAV, "comp")
                .filter_map(|c| match c.attr("name") {
                    Some("VEVENT") => Some(ComponentKind::Event),
                    Some("VTODO") => Some(ComponentKind::Todo),
                    _ => None,
                })
                .collect(),
            None => vec![ComponentKind::Event, ComponentKind::Todo],
        };

        Ok(Calendar {
            name: r
                .prop_text(DAV, "displayname")
                .map_or_else(|| percent_decode(&id), str::to_owned),
            color: r
                .prop_text(APPLE_ICAL, "calendar-color")
                .and_then(normalize_color),
            description: r
                .prop_text(CALDAV, "calendar-description")
                .map(str::to_owned),
            ctag: r.prop_text(CALSERVER, "getctag").map(str::to_owned),
            components,
            id,
            url,
        })
    }

    async fn propfind(&self, url: &Url, depth: u8, body: &str) -> Result<Vec<DavResponse>, Error> {
        self.dav_request(PROPFIND, url, depth, body.to_owned())
            .await
    }

    /// Send a WebDAV request that answers with `207 Multi-Status`.
    async fn dav_request(
        &self,
        method: &[u8],
        url: &Url,
        depth: u8,
        body: String,
    ) -> Result<Vec<DavResponse>, Error> {
        let method = Method::from_bytes(method).expect("valid method");
        let resp = self
            .request(method.clone(), url)
            .header("Depth", depth.to_string())
            .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
            .body(body)
            .send()
            .await?;
        match resp.status() {
            StatusCode::MULTI_STATUS => xml::parse_multistatus(&resp.text().await?),
            StatusCode::NOT_FOUND => Err(Error::NotFound),
            status => Err(Error::Status {
                method,
                url: url.clone(),
                status,
            }),
        }
    }

    /// A request to Radicale, authenticated as the service account.
    fn request(&self, method: Method, url: &Url) -> reqwest::RequestBuilder {
        self.http
            .request(method, url.clone())
            .basic_auth(&self.username, Some(&self.password))
    }

    /// URL of a calendar collection from its API id.
    pub async fn calendar_url(&self, id: &str) -> Result<Url, Error> {
        if !valid_segment(id) {
            return Err(Error::NotFound);
        }
        let home = self.calendar_home().await?;
        self.resolve_in(&with_trailing_slash(home), &format!("{id}/"))
    }

    /// URL of one `.ics` resource in a calendar.
    pub async fn object_url(&self, calendar: &str, resource: &str) -> Result<Url, Error> {
        if !valid_segment(resource) {
            return Err(Error::NotFound);
        }
        let cal = self.calendar_url(calendar).await?;
        self.resolve_in(&cal, resource)
    }

    pub async fn get_object(
        &self,
        calendar: &str,
        resource: &str,
    ) -> Result<CalendarObject, Error> {
        let url = self.object_url(calendar, resource).await?;
        let resp = self.request(Method::GET, &url).send().await?;
        let resp = check(resp, Method::GET, &url)?;
        let etag = etag_of(&resp);
        Ok(CalendarObject {
            resource: resource.to_owned(),
            etag,
            data: resp.text().await?,
        })
    }

    /// Write a resource. Returns the new ETag if the server sent one.
    pub async fn put_object(
        &self,
        calendar: &str,
        resource: &str,
        data: String,
        precondition: Precondition<'_>,
    ) -> Result<Option<String>, Error> {
        let url = self.object_url(calendar, resource).await?;
        let req = self
            .request(Method::PUT, &url)
            .header(header::CONTENT_TYPE, "text/calendar; charset=utf-8")
            .body(data);
        let req = match precondition {
            Precondition::IfMatch(etag) => req.header(header::IF_MATCH, etag),
            Precondition::IfNoneMatch => req.header(header::IF_NONE_MATCH, "*"),
        };
        let resp = check(req.send().await?, Method::PUT, &url)?;
        Ok(etag_of(&resp))
    }

    pub async fn delete_object(
        &self,
        calendar: &str,
        resource: &str,
        etag: &str,
    ) -> Result<(), Error> {
        let url = self.object_url(calendar, resource).await?;
        let req = self
            .request(Method::DELETE, &url)
            .header(header::IF_MATCH, etag);
        check(req.send().await?, Method::DELETE, &url)?;
        Ok(())
    }

    /// Move a resource to another calendar (WebDAV MOVE, never overwriting).
    pub async fn move_object(
        &self,
        from: &str,
        resource: &str,
        to: &str,
        etag: Option<&str>,
    ) -> Result<(), Error> {
        let src = self.object_url(from, resource).await?;
        let dst = self.object_url(to, resource).await?;
        let method = Method::from_bytes(b"MOVE").expect("valid method");
        let mut req = self
            .request(method.clone(), &src)
            .header("Destination", dst.as_str())
            .header("Overwrite", "F");
        if let Some(etag) = etag {
            req = req.header(header::IF_MATCH, etag);
        }
        check(req.send().await?, method, &src)?;
        Ok(())
    }

    /// Fetch the calendar objects in a calendar that contain the given component,
    /// optionally limited to a UTC time range (the server expands recurrences for this).
    pub async fn query(
        &self,
        calendar_id: &str,
        component: ComponentKind,
        range: Option<(DateTime<Utc>, DateTime<Utc>)>,
    ) -> Result<Vec<CalendarObject>, Error> {
        if component == ComponentKind::Todo && !self.tasks {
            return Ok(Vec::new());
        }
        let url = self.calendar_url(calendar_id).await?;
        let comp = component.ical_name();
        let time_range = range
            .map(|(start, end)| {
                format!(
                    r#"<c:time-range start="{}" end="{}"/>"#,
                    format_utc(start),
                    format_utc(end)
                )
            })
            .unwrap_or_default();
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop><d:getetag/><c:calendar-data/></d:prop>
  <c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="{comp}">{time_range}</c:comp-filter></c:comp-filter></c:filter>
</c:calendar-query>"#
        );
        let responses = self.dav_request(REPORT, &url, 1, body).await?;
        Ok(responses
            .into_iter()
            .filter_map(|r| {
                let data = r.prop_text(CALDAV, "calendar-data")?.to_owned();
                let href = self.resolve_in(&url, &r.href).ok()?;
                let resource = href.path_segments()?.rfind(|s| !s.is_empty())?.to_owned();
                Some(CalendarObject {
                    resource,
                    etag: r.prop_text(DAV, "getetag").map(str::to_owned),
                    data,
                })
            })
            .collect())
    }

    /// Resolve an href from the server against the base URL.
    fn resolve(&self, href: &str) -> Result<Url, Error> {
        self.resolve_in(&self.base, href)
    }

    /// Resolve an href against the URL it was returned for, refusing to follow it
    /// to another server (we only ever send credentials to the one we were given).
    fn resolve_in(&self, from: &Url, href: &str) -> Result<Url, Error> {
        let url = from
            .join(href)
            .map_err(|e| Error::Protocol(format!("bad href {href:?}: {e}")))?;
        if !same_server(&self.base, &url) {
            return Err(Error::Protocol(format!(
                "href {href:?} points outside the calendar server"
            )));
        }
        Ok(url)
    }
}

/// Whether we may send credentials to `url`: the same origin as `base`, or, for
/// iCloud, another `*.icloud.com` host over https (it shards accounts across
/// `pNN-caldav.icloud.com`, and says so in the calendar home it returns).
fn same_server(base: &Url, url: &Url) -> bool {
    if url.origin() == base.origin() {
        return true;
    }
    let icloud = |u: &Url| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h == "icloud.com" || h.ends_with(".icloud.com"))
    };
    icloud(base) && icloud(url)
}

fn with_trailing_slash(url: &Url) -> Url {
    let mut url = url.clone();
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    url
}

/// Precondition for a write, guarding against lost updates.
#[derive(Debug, Clone, Copy)]
pub enum Precondition<'a> {
    /// Only if the resource still has this ETag.
    IfMatch(&'a str),
    /// Only if the resource doesn't exist yet.
    IfNoneMatch,
}

/// A single path segment we're willing to put into a URL.
fn valid_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains(['/', '\\', '?', '#'])
        && !s.chars().any(char::is_control)
}

fn check(resp: reqwest::Response, method: Method, url: &Url) -> Result<reqwest::Response, Error> {
    match resp.status() {
        s if s.is_success() => Ok(resp),
        StatusCode::PRECONDITION_FAILED => Err(Error::PreconditionFailed),
        StatusCode::NOT_FOUND => Err(Error::NotFound),
        status => Err(Error::Status {
            method,
            url: url.clone(),
            status,
        }),
    }
}

fn etag_of(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// Apple clients store `#RRGGBBAA`; the UI wants `#rrggbb`.
fn normalize_color(raw: &str) -> Option<String> {
    let hex = raw.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 | 8 => Some(format!("#{}", hex[..6].to_ascii_lowercase())),
        _ => None,
    }
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map_or_else(|| s.to_owned(), |(_, v)| v.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(normalize_color("#FF8800FF").as_deref(), Some("#ff8800"));
        assert_eq!(normalize_color("#abcdef").as_deref(), Some("#abcdef"));
        assert_eq!(normalize_color("red"), None);
        assert_eq!(normalize_color("#abc"), None);
    }

    #[test]
    fn decodes_ids_for_fallback_names() {
        assert_eq!(percent_decode("work%20cal"), "work cal");
        assert_eq!(percent_decode("a+b"), "a+b");
    }

    #[test]
    fn refuses_cross_origin_hrefs() {
        let c = CalDavClient::new(
            "http://radicale:5232/".parse().unwrap(),
            "u".into(),
            "p".into(),
        )
        .unwrap();
        assert!(c.resolve("/u/cal/").is_ok());
        assert!(c.resolve("https://evil.example/u/").is_err());
    }

    fn icloud() -> CalDavClient {
        CalDavClient::new(
            "https://caldav.icloud.com/".parse().unwrap(),
            "me@icloud.com".into(),
            "app-password".into(),
        )
        .unwrap()
    }

    #[test]
    fn follows_icloud_to_its_sharded_host() {
        let c = icloud();
        let home = c
            .resolve_in(
                &"https://caldav.icloud.com/123/principal/".parse().unwrap(),
                "https://p12-caldav.icloud.com:443/123/calendars/",
            )
            .unwrap();
        assert_eq!(home.as_str(), "https://p12-caldav.icloud.com/123/calendars/");
        // Relative hrefs stay on the host they were returned for.
        assert_eq!(
            c.resolve_in(&home, "/123/calendars/abc/").unwrap().as_str(),
            "https://p12-caldav.icloud.com/123/calendars/abc/"
        );
        // But never to anywhere else, nor over plain http, nor to a look-alike.
        for bad in [
            "https://evil.example/123/",
            "http://p12-caldav.icloud.com/123/",
            "https://icloud.com.evil.example/123/",
            "https://notricloud.com/123/",
        ] {
            assert!(c.resolve_in(&home, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn other_servers_never_follow_to_icloud() {
        let c = CalDavClient::new(
            "https://radicale.example/".parse().unwrap(),
            "u".into(),
            "p".into(),
        )
        .unwrap();
        assert!(c.resolve("https://p12-caldav.icloud.com/123/").is_err());
    }

    #[tokio::test]
    async fn builds_item_urls_on_the_discovered_home() {
        let c = icloud();
        c.home
            .set("https://p12-caldav.icloud.com/123/calendars".parse().unwrap())
            .unwrap();
        assert_eq!(
            c.calendar_url("home").await.unwrap().as_str(),
            "https://p12-caldav.icloud.com/123/calendars/home/"
        );
        assert_eq!(
            c.object_url("home", "e1.ics").await.unwrap().as_str(),
            "https://p12-caldav.icloud.com/123/calendars/home/e1.ics"
        );
    }
}
