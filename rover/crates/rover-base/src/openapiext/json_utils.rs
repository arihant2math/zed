//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/JsonUtils.kt

use serde_json::{Map, Number, Value};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JsonParseError {
    #[error("malformed JSON: {0}")]
    Syntax(String),
    #[error("not a JSON object")]
    NotAnObject,
}

pub struct JsonUtils;

impl JsonUtils {
    pub fn try_parse_json_object(
        content: Option<&str>,
        lenient: bool,
    ) -> Option<Map<String, Value>> {
        JsonUtils::parse_json_object(content, lenient).ok()
    }

    /// Parses a JSON object. In lenient mode, the syntax extensions of Gson's lenient
    /// `JsonReader` are accepted: comments, single-quoted and unquoted strings, `=`/`=>` name
    /// separators, `;` separators and empty array elements.
    pub fn parse_json_object(
        content: Option<&str>,
        lenient: bool,
    ) -> Result<Map<String, Value>, JsonParseError> {
        let content = content.unwrap_or("");
        let value = match serde_json::from_str::<Value>(content) {
            Ok(value) => value,
            Err(error) if !lenient => return Err(JsonParseError::Syntax(error.to_string())),
            Err(_) => LenientReader::new(content).read_document()?,
        };
        match value {
            Value::Object(object) => Ok(object),
            _ => Err(JsonParseError::NotAnObject),
        }
    }
}

struct LenientReader<'a> {
    text: &'a str,
    position: usize,
}

impl<'a> LenientReader<'a> {
    fn new(text: &'a str) -> LenientReader<'a> {
        let text = text.strip_prefix(")]}'\n").unwrap_or(text);
        LenientReader { text, position: 0 }
    }

    fn error<T>(&self, message: &str) -> Result<T, JsonParseError> {
        Err(JsonParseError::Syntax(format!(
            "{message} at offset {}",
            self.position
        )))
    }

    fn peek(&self) -> Option<char> {
        self.text[self.position..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.position += c.len_utf8();
        Some(c)
    }

    fn read_document(&mut self) -> Result<Value, JsonParseError> {
        let value = match self.next_non_whitespace() {
            None => Value::Null,
            Some(_) => self.read_value()?,
        };
        if !value.is_null() && self.next_non_whitespace().is_some() {
            return self.error("Did not consume the entire document");
        }
        Ok(value)
    }

    /// Skips whitespace and comments, returning the next significant character.
    fn next_non_whitespace(&mut self) -> Option<char> {
        loop {
            let c = self.peek()?;
            let rest = &self.text[self.position..];
            if c.is_ascii_whitespace() {
                self.bump();
            } else if c == '#' || rest.starts_with("//") {
                self.position += rest.find('\n').unwrap_or(rest.len());
            } else if let Some(comment) = rest.strip_prefix("/*") {
                match comment.find("*/") {
                    Some(end) => self.position += end + 4,
                    None => {
                        self.position = self.text.len();
                        return Some('/');
                    }
                }
            } else {
                return Some(c);
            }
        }
    }

    fn read_value(&mut self) -> Result<Value, JsonParseError> {
        match self.next_non_whitespace() {
            Some('{') => {
                self.bump();
                self.read_object()
            }
            Some('[') => {
                self.bump();
                self.read_array()
            }
            Some(quote @ ('"' | '\'')) => {
                self.bump();
                Ok(Value::String(self.read_quoted(quote)?))
            }
            Some(_) => self.read_literal_value(),
            None => self.error("End of input"),
        }
    }

    fn read_object(&mut self) -> Result<Value, JsonParseError> {
        let mut object = Map::new();
        if self.next_non_whitespace() == Some('}') {
            self.bump();
            return Ok(Value::Object(object));
        }
        loop {
            let name = match self.next_non_whitespace() {
                Some(quote @ ('"' | '\'')) => {
                    self.bump();
                    self.read_quoted(quote)?
                }
                Some(c) if !is_literal_terminator(c) => self.read_literal(),
                _ => return self.error("Expected name"),
            };
            match self.next_non_whitespace() {
                Some(':') => {
                    self.bump();
                }
                Some('=') => {
                    self.bump();
                    if self.peek() == Some('>') {
                        self.bump();
                    }
                }
                _ => return self.error("Expected ':'"),
            }
            let value = self.read_value()?;
            object.insert(name, value);
            match self.next_non_whitespace() {
                Some(',' | ';') => {
                    self.bump();
                }
                Some('}') => {
                    self.bump();
                    return Ok(Value::Object(object));
                }
                _ => return self.error("Unterminated object"),
            }
        }
    }

    fn read_array(&mut self) -> Result<Value, JsonParseError> {
        let mut array = Vec::new();
        if self.next_non_whitespace() == Some(']') {
            self.bump();
            return Ok(Value::Array(array));
        }
        loop {
            match self.next_non_whitespace() {
                Some(',' | ';') => {
                    array.push(Value::Null);
                    self.bump();
                    continue;
                }
                Some(']') => {
                    array.push(Value::Null);
                    self.bump();
                    return Ok(Value::Array(array));
                }
                _ => array.push(self.read_value()?),
            }
            match self.next_non_whitespace() {
                Some(',' | ';') => {
                    self.bump();
                }
                Some(']') => {
                    self.bump();
                    return Ok(Value::Array(array));
                }
                _ => return self.error("Unterminated array"),
            }
        }
    }

    fn read_quoted(&mut self, quote: char) -> Result<String, JsonParseError> {
        let mut result = String::new();
        loop {
            match self.bump() {
                None => return self.error("Unterminated string"),
                Some(c) if c == quote => return Ok(result),
                Some('\\') => result.push(self.read_escape()?),
                Some(c) => result.push(c),
            }
        }
    }

    fn read_escape(&mut self) -> Result<char, JsonParseError> {
        Ok(match self.bump() {
            Some('u') => {
                let start = self.position;
                let hex = self.text.get(start..start + 4).unwrap_or("");
                let Some(code) = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 4)
                else {
                    return self.error("Malformed Unicode escape");
                };
                self.position += 4;
                char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
            }
            Some('t') => '\t',
            Some('b') => '\u{8}',
            Some('n') | Some('\n') => '\n',
            Some('r') => '\r',
            Some('f') => '\u{c}',
            Some(c @ ('\'' | '"' | '\\' | '/')) => c,
            _ => return self.error("Invalid escape sequence"),
        })
    }

    fn read_literal(&mut self) -> String {
        let start = self.position;
        while self.peek().is_some_and(|c| !is_literal_terminator(c)) {
            self.bump();
        }
        self.text[start..self.position].to_owned()
    }

    fn read_literal_value(&mut self) -> Result<Value, JsonParseError> {
        let literal = self.read_literal();
        if literal.is_empty() {
            return self.error("Expected value");
        }
        let value = match literal.to_ascii_lowercase().as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "null" => Value::Null,
            _ => match serde_json::from_str::<Number>(&literal) {
                Ok(number) => Value::Number(number),
                Err(_) => Value::String(literal),
            },
        };
        Ok(value)
    }
}

fn is_literal_terminator(c: char) -> bool {
    matches!(
        c,
        '/' | '\\'
            | ';'
            | '#'
            | '='
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ','
            | ' '
            | '\t'
            | '\u{c}'
            | '\r'
            | '\n'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(text: &str) -> Value {
        Value::Object(JsonUtils::parse_json_object(Some(text), true).unwrap())
    }

    #[test]
    fn strict_json() {
        assert_eq!(
            parse(r#"{"reason": "compiler-artifact", "fresh": true}"#)["fresh"],
            json!(true)
        );
        assert_eq!(
            JsonUtils::parse_json_object(Some("[1, 2]"), true),
            Err(JsonParseError::NotAnObject)
        );
        assert_eq!(
            JsonUtils::parse_json_object(None, true),
            Err(JsonParseError::NotAnObject)
        );
        assert!(JsonUtils::parse_json_object(Some("{a: 1}"), false).is_err());
        assert_eq!(
            JsonUtils::try_parse_json_object(Some("   Compiling foo"), true),
            None
        );
        assert_eq!(JsonUtils::try_parse_json_object(Some("{} {}"), true), None);
    }

    #[test]
    fn lenient_json() {
        assert_eq!(
            parse(
                "// comment\n{a: 1, 'b' = 'two'; c => [1,,null,], /* x */ d: TRUE, # y\n e: 1.5e3, f: some-text}"
            ),
            json!({
                "a": 1,
                "b": "two",
                "c": [1, null, null, null],
                "d": true,
                "e": 1.5e3,
                "f": "some-text",
            })
        );
        assert_eq!(parse(r#"{"esc": 'it\'s \u0041'}"#)["esc"], json!("it's A"));
        assert!(JsonUtils::parse_json_object(Some("{a: 1,}"), true).is_err());
        assert!(JsonUtils::parse_json_object(Some("{a 1}"), true).is_err());
    }
}
