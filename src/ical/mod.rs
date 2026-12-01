//! Lossless iCalendar (RFC 5545) content-line parsing and serialisation.
//!
//! We keep the whole component tree, including properties and components we
//! don't understand, so that edits (Phase 3) can change only what the user
//! touched and write everything else back untouched.

pub mod time;
pub mod vtimezone;

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub properties: Vec<Property>,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    /// Upper-cased property name.
    pub name: String,
    /// Parameters with upper-cased names and unquoted values.
    pub params: Vec<(String, String)>,
    /// The raw (still escaped) value.
    pub value: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("line {0}: malformed content line")]
    Malformed(usize),
    #[error("line {line}: END:{found} does not match BEGIN:{expected}")]
    Mismatched {
        line: usize,
        expected: String,
        found: String,
    },
    #[error("unterminated component {0}")]
    Unterminated(String),
    #[error("no VCALENDAR found")]
    NoCalendar,
}

impl Component {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            properties: Vec::new(),
            components: Vec::new(),
        }
    }

    pub fn prop(&self, name: &str) -> Option<&Property> {
        self.properties
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn props<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Property> + 'a {
        self.properties
            .iter()
            .filter(move |p| p.name.eq_ignore_ascii_case(name))
    }

    /// Unescaped TEXT value of a property, `None` if absent or empty.
    pub fn text(&self, name: &str) -> Option<String> {
        self.prop(name)
            .map(|p| unescape_text(&p.value))
            .filter(|t| !t.is_empty())
    }

    /// Replace every property called `name` with `prop`, at the position of the
    /// first one (or at the end if there was none).
    pub fn set(&mut self, prop: Property) {
        let at = self
            .properties
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(&prop.name));
        self.remove(&prop.name.clone());
        match at {
            Some(i) => self.properties.insert(i.min(self.properties.len()), prop),
            None => self.properties.push(prop),
        }
    }

    /// Insert `prop` right after the first property called `after` (or at the end).
    pub fn insert_after(&mut self, after: &str, prop: Property) {
        match self
            .properties
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(after))
        {
            Some(i) => self.properties.insert(i + 1, prop),
            None => self.properties.push(prop),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.properties
            .retain(|p| !p.name.eq_ignore_ascii_case(name));
    }

    /// Set a TEXT property from an unescaped value; an empty value removes it.
    pub fn set_text(&mut self, name: &str, value: &str) {
        if value.is_empty() {
            self.remove(name);
        } else {
            self.set(Property::new(name, escape_text(value)));
        }
    }

    /// The first `name` child that isn't an overridden instance (no
    /// RECURRENCE-ID): the item itself, or the master of a series.
    pub fn master(&self, name: &str) -> Option<&Component> {
        self.components
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name) && c.prop("RECURRENCE-ID").is_none())
    }

    /// Mutable [`Component::master`].
    pub fn master_mut(&mut self, name: &str) -> Option<&mut Component> {
        self.components
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(name) && c.prop("RECURRENCE-ID").is_none())
    }

    pub fn children_mut<'a>(
        &'a mut self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a mut Component> + 'a {
        self.components
            .iter_mut()
            .filter(move |c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Component> + 'a {
        self.components
            .iter()
            .filter(move |c| c.name.eq_ignore_ascii_case(name))
    }

    /// Serialise with CRLF line endings and 75-octet folding.
    pub fn to_ics(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out);
        out
    }

    fn write_to(&self, out: &mut String) {
        write_folded(out, &format!("BEGIN:{}", self.name));
        for p in &self.properties {
            write_folded(out, &p.to_line());
        }
        for c in &self.components {
            c.write_to(out);
        }
        write_folded(out, &format!("END:{}", self.name));
    }
}

impl Property {
    pub fn new(name: &str, value: impl Into<String>) -> Self {
        Self {
            name: name.to_ascii_uppercase(),
            params: Vec::new(),
            value: value.into(),
        }
    }

    pub fn with_param(mut self, key: &str, value: &str) -> Self {
        self.params
            .push((key.to_ascii_uppercase(), value.to_owned()));
        self
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn to_line(&self) -> String {
        let mut line = self.name.clone();
        for (k, v) in &self.params {
            let needs_quotes = v.contains([';', ':', ',']);
            if needs_quotes {
                let _ = write!(line, ";{k}=\"{v}\"");
            } else {
                let _ = write!(line, ";{k}={v}");
            }
        }
        line.push(':');
        line.push_str(&self.value);
        line
    }
}

/// An empty VCALENDAR carrying VERSION and PRODID.
pub fn new_calendar(prodid: &str) -> Component {
    let mut cal = Component::new("VCALENDAR");
    cal.properties.push(Property::new("VERSION", "2.0"));
    cal.properties.push(Property::new("PRODID", prodid));
    cal
}

/// Parse an iCalendar object and return its (first) VCALENDAR.
pub fn parse_calendar(input: &str) -> Result<Component, ParseError> {
    parse(input)?
        .into_iter()
        .find(|c| c.name == "VCALENDAR")
        .ok_or(ParseError::NoCalendar)
}

/// Parse all top-level components.
pub fn parse(input: &str) -> Result<Vec<Component>, ParseError> {
    let mut roots = Vec::new();
    let mut stack: Vec<Component> = Vec::new();

    for (line_no, line) in unfold(input) {
        if line.trim().is_empty() {
            continue;
        }
        let prop = parse_line(&line).ok_or(ParseError::Malformed(line_no))?;
        match prop.name.as_str() {
            "BEGIN" => stack.push(Component::new(&prop.value.to_ascii_uppercase())),
            "END" => {
                let done = stack.pop().ok_or(ParseError::Malformed(line_no))?;
                if !done.name.eq_ignore_ascii_case(&prop.value) {
                    return Err(ParseError::Mismatched {
                        line: line_no,
                        expected: done.name,
                        found: prop.value,
                    });
                }
                match stack.last_mut() {
                    Some(parent) => parent.components.push(done),
                    None => roots.push(done),
                }
            }
            _ => match stack.last_mut() {
                Some(c) => c.properties.push(prop),
                None => return Err(ParseError::Malformed(line_no)),
            },
        }
    }
    if let Some(open) = stack.pop() {
        return Err(ParseError::Unterminated(open.name));
    }
    Ok(roots)
}

/// Join folded lines. Yields (1-based line number of the first physical line, logical line).
fn unfold(input: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for (i, raw) in input.split('\n').enumerate() {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match raw.strip_prefix([' ', '\t']) {
            Some(cont) if !out.is_empty() => out.last_mut().expect("non-empty").1.push_str(cont),
            _ => out.push((i + 1, raw.to_owned())),
        }
    }
    out
}

fn parse_line(line: &str) -> Option<Property> {
    // The name ends at the first ';' or ':'.
    let name_end = line.find([';', ':'])?;
    let name = line[..name_end].trim();
    if name.is_empty() {
        return None;
    }

    let mut params = Vec::new();
    let mut rest = &line[name_end..];
    while let Some(after) = rest.strip_prefix(';') {
        let eq = after.find('=')?;
        let key = after[..eq].trim().to_ascii_uppercase();
        let mut value = String::new();
        let mut in_quotes = false;
        let mut end = None;
        for (i, ch) in after[eq + 1..].char_indices() {
            match ch {
                '"' => in_quotes = !in_quotes,
                ';' | ':' if !in_quotes => {
                    end = Some(eq + 1 + i);
                    break;
                }
                _ => value.push(ch),
            }
        }
        params.push((key, value));
        rest = &after[end?..];
    }
    let value = rest.strip_prefix(':')?;
    Some(Property {
        name: name.to_ascii_uppercase(),
        params,
        value: value.to_owned(),
    })
}

fn write_folded(out: &mut String, line: &str) {
    const MAX: usize = 75;
    let mut width = 0;
    for ch in line.chars() {
        let len = ch.len_utf8();
        if width + len > MAX {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(ch);
        width += len;
    }
    out.push_str("\r\n");
}

pub fn unescape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

pub fn escape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPLE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Apple Inc.//macOS 15.0//EN\r\nCALSCALE:GREGORIAN\r\nBEGIN:VTIMEZONE\r\nTZID:Pacific/Auckland\r\nBEGIN:DAYLIGHT\r\nTZOFFSETFROM:+1200\r\nRRULE:FREQ=YEARLY;BYMONTH=9;BYDAY=-1SU\r\nDTSTART:20070930T020000\r\nTZNAME:NZDT\r\nTZOFFSETTO:+1300\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:ABC-123\r\nDTSTART;TZID=Pacific/Auckland:20261201T090000\r\nDTEND;TZID=Pacific/Auckland:20261201T100000\r\nSUMMARY:Standup\\, daily\r\nDESCRIPTION:Line one\\nLine two with a long tail that will need folding becau\r\n se it is longer than seventy-five octets\r\nATTENDEE;CN=\"Doe, Jane\";PARTSTAT=ACCEPTED:mailto:jane@example.com\r\nX-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nDESCRIPTION:Reminder\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn parses_tree_params_and_folding() {
        let cal = parse_calendar(APPLE).unwrap();
        let ev = cal.children("VEVENT").next().unwrap();
        assert_eq!(ev.text("SUMMARY").unwrap(), "Standup, daily");
        assert_eq!(
            ev.text("DESCRIPTION").unwrap(),
            "Line one\nLine two with a long tail that will need folding because it is longer than seventy-five octets"
        );
        let att = ev.prop("ATTENDEE").unwrap();
        assert_eq!(att.param("cn"), Some("Doe, Jane"));
        assert_eq!(att.value, "mailto:jane@example.com");
        assert_eq!(
            ev.prop("DTSTART").unwrap().param("TZID"),
            Some("Pacific/Auckland")
        );
        assert_eq!(ev.children("VALARM").count(), 1);
        assert_eq!(
            cal.children("VTIMEZONE").next().unwrap().components.len(),
            1
        );
    }

    #[test]
    fn round_trips_losslessly() {
        let cal = parse_calendar(APPLE).unwrap();
        let again = parse_calendar(&cal.to_ics()).unwrap();
        assert_eq!(cal, again);
        assert!(cal.to_ics().lines().all(|l| l.len() <= 75));
    }

    #[test]
    fn folding_respects_utf8() {
        let mut c = Component::new("VEVENT");
        let summary = "日本語のテキスト".repeat(10);
        c.properties.push(Property {
            name: "SUMMARY".into(),
            params: vec![],
            value: summary.clone(),
        });
        let ics = c.to_ics();
        assert!(ics.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(parse(&ics).unwrap()[0].text("SUMMARY").unwrap(), summary);
    }

    #[test]
    fn accepts_lf_only_and_lowercase() {
        let cal = parse_calendar(
            "begin:vcalendar\nbegin:vevent\nsummary:Hi\nend:vevent\nend:vcalendar\n",
        )
        .unwrap();
        assert_eq!(
            cal.children("VEVENT")
                .next()
                .unwrap()
                .text("SUMMARY")
                .unwrap(),
            "Hi"
        );
    }

    #[test]
    fn errors() {
        assert_eq!(
            parse("BEGIN:VCALENDAR\nEND:VEVENT\n"),
            Err(ParseError::Mismatched {
                line: 2,
                expected: "VCALENDAR".into(),
                found: "VEVENT".into()
            })
        );
        assert_eq!(
            parse("BEGIN:VCALENDAR\n"),
            Err(ParseError::Unterminated("VCALENDAR".into()))
        );
        assert_eq!(
            parse("BEGIN:VCALENDAR\nnocolon\nEND:VCALENDAR"),
            Err(ParseError::Malformed(2))
        );
    }

    #[test]
    fn text_escaping() {
        let s = "a, b; c\\d\ne";
        assert_eq!(unescape_text(&escape_text(s)), s);
    }
}
