//! The XML of IntelliJ's persisted component states: a minimal element tree read and written
//! like JDOM (`elementFromXmlString`, `toXmlString`), and the bean binding of
//! `XmlSerializer` between `<option name=".." value=".." />` elements and the serde form of a
//! settings state.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// An XML element with its attributes and child elements; text content is not kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmlElement {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<XmlElement>,
}

impl XmlElement {
    pub fn new(name: impl Into<String>) -> XmlElement {
        XmlElement {
            name: name.into(),
            attributes: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn with_attribute(mut self, name: &str, value: impl Into<String>) -> XmlElement {
        self.attributes.push((name.to_owned(), value.into()));
        self
    }

    pub fn with_child(mut self, child: XmlElement) -> XmlElement {
        self.children.push(child);
        self
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlElement> {
        self.children.iter().filter(move |it| it.name == name)
    }

    /// `Element.toXmlString()`: JDOM's pretty format with two-space indents.
    pub fn to_xml_string(&self) -> String {
        let mut out = String::new();
        self.write(0, &mut out);
        out
    }

    fn write(&self, depth: usize, out: &mut String) {
        let indent = "  ".repeat(depth);
        out.push_str(&indent);
        out.push('<');
        out.push_str(&self.name);
        for (key, value) in &self.attributes {
            out.push_str(&format!(" {key}=\"{}\"", escape(value)));
        }
        if self.children.is_empty() {
            out.push_str(" />");
            return;
        }
        out.push('>');
        for child in &self.children {
            out.push('\n');
            child.write(depth + 1, out);
        }
        out.push('\n');
        out.push_str(&indent);
        out.push_str(&format!("</{}>", self.name));
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';') else {
            break;
        };
        let entity = &rest[1..end];
        let resolved = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "amp" => Some('&'),
            _ => entity.strip_prefix('#').and_then(|code| {
                let code = match code.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => code.parse(),
                };
                code.ok().and_then(char::from_u32)
            }),
        };
        match resolved {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `elementFromXmlString`: parses an XML document consisting of elements with attributes.
#[track_caller]
pub fn element_from_xml_string(xml: &str) -> XmlElement {
    let mut parser = Parser { rest: xml.trim() };
    if parser.rest.starts_with("<?") {
        let end = parser
            .rest
            .find("?>")
            .expect("an unterminated XML declaration");
        parser.rest = parser.rest[end + 2..].trim_start();
    }
    parser.skip_comments();
    let element = parser.element();
    parser.skip_comments();
    assert!(
        parser.rest.trim().is_empty(),
        "trailing content after the root element: `{}`",
        parser.rest
    );
    element
}

struct Parser<'a> {
    rest: &'a str,
}

impl Parser<'_> {
    #[track_caller]
    fn skip_comments(&mut self) {
        loop {
            self.rest = self.rest.trim_start();
            let Some(comment) = self.rest.strip_prefix("<!--") else {
                return;
            };
            let end = comment.find("-->").expect("an unterminated XML comment");
            self.rest = &comment[end + 3..];
        }
    }

    #[track_caller]
    fn expect(&mut self, token: &str) {
        assert!(
            self.rest.starts_with(token),
            "expected `{token}` at `{}`",
            self.rest
        );
        self.rest = &self.rest[token.len()..];
    }

    fn name(&mut self) -> String {
        let end = self
            .rest
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '>' | '='))
            .unwrap_or(self.rest.len());
        let name = self.rest[..end].to_owned();
        self.rest = &self.rest[end..];
        name
    }

    #[track_caller]
    fn element(&mut self) -> XmlElement {
        self.expect("<");
        let mut element = XmlElement::new(self.name());
        loop {
            self.rest = self.rest.trim_start();
            if self.rest.starts_with("/>") {
                self.rest = &self.rest[2..];
                return element;
            }
            if self.rest.starts_with('>') {
                self.rest = &self.rest[1..];
                break;
            }
            let key = self.name();
            self.rest = self.rest.trim_start();
            self.expect("=");
            self.rest = self.rest.trim_start();
            self.expect("\"");
            let end = self
                .rest
                .find('"')
                .expect("an unterminated attribute value");
            let value = unescape(&self.rest[..end]);
            self.rest = &self.rest[end + 1..];
            element.attributes.push((key, value));
        }
        loop {
            let text_end = self.rest.find('<').expect("an unterminated element");
            self.rest = &self.rest[text_end..];
            if self.rest.starts_with("<!--") {
                self.skip_comments();
                continue;
            }
            if self.rest.starts_with("</") {
                self.rest = &self.rest[2..];
                let name = self.name();
                assert_eq!(element.name, name, "mismatched closing tag");
                self.rest = self.rest.trim_start();
                self.expect(">");
                return element;
            }
            element.children.push(self.element());
        }
    }
}

/// `XmlSerializer.deserialize(element, T::class.java)`: the bean whose properties are set from
/// the `<option>` children of `element`; options the bean doesn't have are ignored.
#[track_caller]
pub fn deserialize_bean<T: Serialize + DeserializeOwned + Default>(element: &XmlElement) -> T {
    let Value::Object(defaults) = to_value(&T::default()) else {
        panic!("a bean serializes to an object");
    };
    let mut bean = Map::new();
    for option in element.children_named("option") {
        let Some(name) = option.attribute("name") else {
            continue;
        };
        let Some(default) = defaults.get(name) else {
            continue;
        };
        let value = match option.attribute("value") {
            Some(value) => match default {
                Value::Bool(_) => Value::Bool(value == "true"),
                Value::Number(_) => value
                    .parse::<i64>()
                    .map(Value::from)
                    .or_else(|_| value.parse::<f64>().map(Value::from))
                    .unwrap_or_else(|_| panic!("`{name}` is not a number: `{value}`")),
                _ => Value::String(value.to_owned()),
            },
            None => {
                let entries = option
                    .children_named("map")
                    .flat_map(|it| it.children_named("entry"))
                    .filter_map(|entry| {
                        Some((
                            entry.attribute("key")?.to_owned(),
                            Value::String(entry.attribute("value")?.to_owned()),
                        ))
                    })
                    .collect();
                Value::Object(entries)
            }
        };
        bean.insert(name.to_owned(), value);
    }
    serde_json::from_value(Value::Object(bean))
        .unwrap_or_else(|error| panic!("cannot deserialize `{}`: {error}", element.name))
}

/// `XmlSerializer.serialize(bean)`: an element `name` with an `<option>` per property that
/// differs from its default value, sorted by name.
pub fn serialize_bean<T: Serialize + Default>(name: &str, bean: &T) -> XmlElement {
    let (Value::Object(properties), Value::Object(defaults)) =
        (to_value(bean), to_value(&T::default()))
    else {
        panic!("a bean serializes to an object");
    };
    let mut properties: Vec<(String, Value)> = properties.into_iter().collect();
    properties.sort_by(|(a, _), (b, _)| a.cmp(b));
    let mut element = XmlElement::new(name);
    for (key, value) in properties {
        if value.is_null() || defaults.get(&key) == Some(&value) {
            continue;
        }
        let option = XmlElement::new("option").with_attribute("name", key.as_str());
        let option = match value {
            Value::Object(entries) => {
                let mut map = XmlElement::new("map");
                for (entry_key, entry_value) in entries {
                    map.children.push(
                        XmlElement::new("entry")
                            .with_attribute("key", entry_key)
                            .with_attribute("value", scalar_text(&entry_value)),
                    );
                }
                option.with_child(map)
            }
            scalar => option.with_attribute("value", scalar_text(&scalar)),
        };
        element.children.push(option);
    }
    element
}

fn to_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("invariant: a bean serializes to JSON")
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Bean {
        flag: bool,
        name: Option<String>,
        envs: BTreeMap<String, String>,
    }

    impl Default for Bean {
        fn default() -> Bean {
            Bean {
                flag: true,
                name: None,
                envs: BTreeMap::new(),
            }
        }
    }

    #[test]
    fn round_trips_options() {
        let xml = "<Bean>\n  <option name=\"envs\">\n    <map>\n      <entry key=\"A\" value=\"1\" />\n    </map>\n  </option>\n  <option name=\"flag\" value=\"false\" />\n  <option name=\"name\" value=\"&quot;x&quot;\" />\n</Bean>";
        let bean: Bean = deserialize_bean(&element_from_xml_string(xml));
        assert!(!bean.flag);
        assert_eq!(bean.name.as_deref(), Some("\"x\""));
        assert_eq!(bean.envs.get("A").map(String::as_str), Some("1"));
        assert_eq!(xml, serialize_bean("Bean", &bean).to_xml_string());
    }

    #[test]
    fn skips_defaults() {
        assert_eq!(
            "<Bean />",
            serialize_bean("Bean", &Bean::default()).to_xml_string()
        );
    }

    #[test]
    fn reads_comments_and_character_references() {
        let xml = "<?xml version='1.0'?>\n<!-- a -->\n<set>\n  <!-- b -->\n  <t value=\"x&#10;&#x41;&amp;&unknown;\" />\n</set>\n<!-- c -->";
        let element = element_from_xml_string(xml);
        assert_eq!(element.children.len(), 1);
        assert_eq!(
            element.children[0].attribute("value"),
            Some("x\nA&&unknown;")
        );
    }
}
