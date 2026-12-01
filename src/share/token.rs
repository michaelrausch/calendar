//! The share token on an event, and the public path it unlocks.

use url::Url;

use crate::ical::{Component, Property};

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

/// A path from percent-encoded segments.
pub(super) fn path(segments: &[&str]) -> String {
    let mut u = Url::parse("http://x/").expect("valid base");
    u.path_segments_mut().expect("base URL").extend(segments);
    u.path().to_owned()
}

/// Does `token` look like one we issue (32 hex digits)?
pub(super) fn well_formed(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Compare without exiting early, so timing doesn't reveal the token.
pub(super) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
