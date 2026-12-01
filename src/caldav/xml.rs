//! Minimal WebDAV `multistatus` parsing into an owned element tree.

use super::Error;

pub const DAV: &str = "DAV:";
pub const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
pub const CALSERVER: &str = "http://calendarserver.org/ns/";
pub const APPLE_ICAL: &str = "http://apple.com/ns/ical/";

/// One `<response>` with the properties that came back with a 2xx status.
#[derive(Debug, Clone)]
pub struct DavResponse {
    pub href: String,
    pub props: Vec<Element>,
}

#[derive(Debug, Clone)]
pub struct Element {
    pub ns: String,
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Element>,
}

impl DavResponse {
    pub fn prop(&self, ns: &str, name: &str) -> Option<&Element> {
        self.props.iter().find(|e| e.is(ns, name))
    }

    /// Trimmed text of a property, `None` if absent or empty.
    pub fn prop_text(&self, ns: &str, name: &str) -> Option<&str> {
        self.prop(ns, name)
            .map(|e| e.text.as_str())
            .filter(|t| !t.is_empty())
    }
}

impl Element {
    pub fn is(&self, ns: &str, name: &str) -> bool {
        self.ns == ns && self.name == name
    }

    pub fn child(&self, ns: &str, name: &str) -> Option<&Element> {
        self.children.iter().find(|e| e.is(ns, name))
    }

    pub fn children_named<'a>(
        &'a self,
        ns: &'a str,
        name: &'a str,
    ) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |e| e.is(ns, name))
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Text of a `<D:href>` child, as used by `current-user-principal` etc.
    pub fn href(&self) -> Option<&str> {
        self.child(DAV, "href")
            .map(|h| h.text.as_str())
            .filter(|t| !t.is_empty())
    }
}

pub fn parse_multistatus(xml: &str) -> Result<Vec<DavResponse>, Error> {
    let doc = roxmltree::Document::parse(xml)?;
    let root = doc.root_element();
    if !is(root, DAV, "multistatus") {
        return Err(Error::Protocol(format!(
            "expected DAV:multistatus, got {}",
            root.tag_name().name()
        )));
    }

    let mut out = Vec::new();
    for resp in root.children().filter(|n| is(*n, DAV, "response")) {
        let Some(href) = child(resp, DAV, "href").and_then(|h| h.text()) else {
            continue;
        };
        let mut props = Vec::new();
        for propstat in resp.children().filter(|n| is(*n, DAV, "propstat")) {
            let ok = child(propstat, DAV, "status")
                .and_then(|s| s.text())
                .is_some_and(status_is_success);
            if !ok {
                continue;
            }
            if let Some(prop) = child(propstat, DAV, "prop") {
                props.extend(prop.children().filter(|n| n.is_element()).map(to_element));
            }
        }
        out.push(DavResponse {
            href: href.trim().to_owned(),
            props,
        });
    }
    Ok(out)
}

/// `HTTP/1.1 200 OK` → true for any 2xx.
fn status_is_success(status_line: &str) -> bool {
    status_line
        .split_whitespace()
        .nth(1)
        .is_some_and(|code| code.starts_with('2'))
}

fn is(node: roxmltree::Node, ns: &str, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name && node.tag_name().namespace() == Some(ns)
}

fn child<'a, 'i>(
    node: roxmltree::Node<'a, 'i>,
    ns: &str,
    name: &str,
) -> Option<roxmltree::Node<'a, 'i>> {
    node.children().find(|n| is(*n, ns, name))
}

fn to_element(node: roxmltree::Node) -> Element {
    let text: String = node
        .children()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect();
    Element {
        ns: node.tag_name().namespace().unwrap_or_default().to_owned(),
        name: node.tag_name().name().to_owned(),
        attrs: node
            .attributes()
            .map(|a| (a.name().to_owned(), a.value().to_owned()))
            .collect(),
        text: text.trim().to_owned(),
        children: node
            .children()
            .filter(|n| n.is_element())
            .map(to_element)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version='1.0' encoding='utf-8'?>
<multistatus xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">
  <response>
    <href>/me/</href>
    <propstat>
      <prop><resourcetype><collection/></resourcetype></prop>
      <status>HTTP/1.1 200 OK</status>
    </propstat>
    <propstat>
      <prop><displayname/><ICAL:calendar-color/></prop>
      <status>HTTP/1.1 404 Not Found</status>
    </propstat>
  </response>
  <response>
    <href>/me/work%20cal/</href>
    <propstat>
      <prop>
        <resourcetype><collection/><C:calendar/></resourcetype>
        <displayname> Work </displayname>
        <ICAL:calendar-color>#ff0000ff</ICAL:calendar-color>
        <CS:getctag>"abc"</CS:getctag>
        <C:supported-calendar-component-set><C:comp name="VEVENT"/><C:comp name="VTODO"/></C:supported-calendar-component-set>
      </prop>
      <status>HTTP/1.1 200 OK</status>
    </propstat>
  </response>
</multistatus>"#;

    #[test]
    fn parses_responses_and_skips_failed_propstats() {
        let rs = parse_multistatus(SAMPLE).unwrap();
        assert_eq!(rs.len(), 2);
        assert_eq!(rs[0].href, "/me/");
        assert!(
            rs[0].prop(DAV, "displayname").is_none(),
            "404 props must be dropped"
        );

        let cal = &rs[1];
        assert_eq!(cal.href, "/me/work%20cal/");
        assert!(
            cal.prop(DAV, "resourcetype")
                .unwrap()
                .child(CALDAV, "calendar")
                .is_some()
        );
        assert_eq!(cal.prop_text(DAV, "displayname"), Some("Work"));
        assert_eq!(
            cal.prop_text(APPLE_ICAL, "calendar-color"),
            Some("#ff0000ff")
        );
        assert_eq!(cal.prop_text(CALSERVER, "getctag"), Some("\"abc\""));
        let comps: Vec<_> = cal
            .prop(CALDAV, "supported-calendar-component-set")
            .unwrap()
            .children_named(CALDAV, "comp")
            .filter_map(|c| c.attr("name"))
            .collect();
        assert_eq!(comps, ["VEVENT", "VTODO"]);
    }

    #[test]
    fn rejects_non_multistatus() {
        assert!(matches!(
            parse_multistatus("<foo/>"),
            Err(Error::Protocol(_))
        ));
        assert!(matches!(parse_multistatus("not xml"), Err(Error::Xml(_))));
    }
}
