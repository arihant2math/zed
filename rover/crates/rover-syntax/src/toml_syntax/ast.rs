use rover_base::text::{TextRange, TextSize};

use crate::ast_traits::{AstChildren, AstNode, AstToken, support};
use crate::green::RawSyntaxKind;
use crate::red::{SyntaxNode, SyntaxToken};

use super::TomlSyntaxKind::{self, *};
use super::lexer::scan_string;
use super::{TOML_KEY_SEGMENT_TOKENS, TOML_LITERALS, TomlSyntaxError};

/// Any typed TOML node.
pub trait TomlElement: AstNode {
    fn containing_file(&self) -> Option<TomlFile> {
        TomlFile::cast(self.syntax().root())
    }
}

/// A table-like node whose entries are key-value pairs.
pub trait TomlKeyValueOwner: TomlElement {
    fn entries(&self) -> AstChildren<TomlKeyValue> {
        support::children(self.syntax())
    }
}

/// A table introduced by a `[header]` or `[[header]]`.
pub trait TomlHeaderOwner: TomlElement {
    fn header(&self) -> Option<TomlTableHeader> {
        support::child(self.syntax())
    }
}

macro_rules! toml_nodes {
    ($($(#[$attr:meta])* $name:ident => $kind:ident,)*) => {$(
        $(#[$attr])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name(SyntaxNode);

        impl AstNode for $name {
            fn can_cast(kind: RawSyntaxKind) -> bool {
                kind == $kind
            }

            fn cast(syntax: SyntaxNode) -> Option<$name> {
                Self::can_cast(syntax.kind()).then(|| $name(syntax))
            }

            fn syntax(&self) -> &SyntaxNode {
                &self.0
            }
        }

        impl TomlElement for $name {}
    )*};
}

macro_rules! toml_node_enums {
    ($($(#[$attr:meta])* $name:ident { $($variant:ident($node:ident),)* })*) => {$(
        $(#[$attr])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant($node),)*
        }

        impl AstNode for $name {
            fn can_cast(kind: RawSyntaxKind) -> bool {
                $($node::can_cast(kind))||*
            }

            fn cast(syntax: SyntaxNode) -> Option<$name> {
                $(
                    if $node::can_cast(syntax.kind()) {
                        return Some($name::$variant($node(syntax)));
                    }
                )*
                None
            }

            fn syntax(&self) -> &SyntaxNode {
                match self {
                    $($name::$variant(node) => node.syntax(),)*
                }
            }
        }

        impl TomlElement for $name {}

        $(
            impl From<$node> for $name {
                fn from(node: $node) -> $name {
                    $name::$variant(node)
                }
            }
        )*
    )*};
}

macro_rules! toml_tokens {
    ($($(#[$attr:meta])* $name:ident => [$($kind:ident),+],)*) => {$(
        $(#[$attr])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name(SyntaxToken);

        impl AstToken for $name {
            fn can_cast(kind: RawSyntaxKind) -> bool {
                $(kind == $kind)||+
            }

            fn cast(syntax: SyntaxToken) -> Option<$name> {
                Self::can_cast(syntax.kind()).then(|| $name(syntax))
            }

            fn syntax(&self) -> &SyntaxToken {
                &self.0
            }
        }
    )*};
}

toml_nodes! {
    TomlFile => TOML_FILE,
    /// `[header]` followed by its entries.
    TomlTable => TOML_TABLE,
    /// `[[header]]` followed by its entries.
    TomlArrayTable => TOML_ARRAY_TABLE,
    /// The `[key]` or `[[key]]` line of a table.
    TomlTableHeader => TOML_TABLE_HEADER,
    TomlKeyValue => TOML_KEY_VALUE,
    /// A possibly dotted key such as `target.'cfg(unix)'.dependencies`.
    TomlKey => TOML_KEY,
    TomlKeySegment => TOML_KEY_SEGMENT,
    TomlLiteral => TOML_LITERAL,
    TomlArray => TOML_ARRAY,
    TomlInlineTable => TOML_INLINE_TABLE,
}

toml_node_enums! {
    TomlValue {
        Literal(TomlLiteral),
        Array(TomlArray),
        InlineTable(TomlInlineTable),
    }

    AnyTomlKeyValueOwner {
        Table(TomlTable),
        ArrayTable(TomlArrayTable),
        InlineTable(TomlInlineTable),
    }

    AnyTomlHeaderOwner {
        Table(TomlTable),
        ArrayTable(TomlArrayTable),
    }
}

toml_tokens! {
    TomlBoolean => [BOOLEAN],
    /// An integer or a float.
    TomlNumber => [INTEGER, FLOAT],
    TomlDateTime => [DATE_TIME],
    /// A basic, literal or multiline string.
    TomlString => [BASIC_STRING, MULTILINE_BASIC_STRING, LITERAL_STRING, MULTILINE_LITERAL_STRING],
}

impl TomlKeyValueOwner for TomlTable {}
impl TomlKeyValueOwner for TomlArrayTable {}
impl TomlKeyValueOwner for TomlInlineTable {}
impl TomlKeyValueOwner for AnyTomlKeyValueOwner {}

impl TomlHeaderOwner for TomlTable {}
impl TomlHeaderOwner for TomlArrayTable {}
impl TomlHeaderOwner for AnyTomlHeaderOwner {}

impl TomlFile {
    /// The key-value pairs before the first table header.
    pub fn entries(&self) -> AstChildren<TomlKeyValue> {
        support::children(&self.0)
    }

    pub fn tables(&self) -> AstChildren<TomlTable> {
        support::children(&self.0)
    }

    pub fn array_tables(&self) -> AstChildren<TomlArrayTable> {
        support::children(&self.0)
    }

    pub fn syntax_errors(&self) -> Vec<TomlSyntaxError> {
        self.0
            .descendants()
            .filter_map(|node| {
                Some(TomlSyntaxError {
                    message: node.error_message()?.into(),
                    range: node.text_range(),
                })
            })
            .collect()
    }
}

impl TomlTableHeader {
    pub fn key(&self) -> Option<TomlKey> {
        support::child(&self.0)
    }
}

impl TomlKeyValue {
    pub fn key(&self) -> Option<TomlKey> {
        support::child(&self.0)
    }

    pub fn value(&self) -> Option<TomlValue> {
        support::child(&self.0)
    }
}

impl TomlKey {
    pub fn segments(&self) -> AstChildren<TomlKeySegment> {
        support::children(&self.0)
    }
}

impl TomlKeySegment {
    pub fn token(&self) -> Option<SyntaxToken> {
        support::token_in(&self.0, TOML_KEY_SEGMENT_TOKENS)
    }

    /// The segment with quotes removed and escapes processed, or `None` for a quoted segment
    /// with invalid escapes.
    pub fn name(&self) -> Option<String> {
        let token = self.token()?;
        match TomlString::cast(token.clone()) {
            Some(string) => string.value(),
            None => Some(token.text().to_owned()),
        }
    }
}

impl TomlLiteral {
    pub fn token(&self) -> Option<SyntaxToken> {
        support::token_in(&self.0, TOML_LITERALS)
    }

    pub fn kind(&self) -> Option<TomlLiteralKind> {
        TomlLiteralKind::from_token(self.token()?)
    }
}

impl TomlArray {
    pub fn elements(&self) -> AstChildren<TomlValue> {
        support::children(&self.0)
    }
}

/// The kind of a [`TomlLiteral`] together with its token.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TomlLiteralKind {
    Boolean(TomlBoolean),
    Number(TomlNumber),
    DateTime(TomlDateTime),
    String(TomlString),
}

impl TomlLiteralKind {
    pub fn from_token(token: SyntaxToken) -> Option<TomlLiteralKind> {
        Some(match TomlSyntaxKind::from_raw(token.kind())? {
            BOOLEAN => TomlLiteralKind::Boolean(TomlBoolean(token)),
            INTEGER | FLOAT => TomlLiteralKind::Number(TomlNumber(token)),
            DATE_TIME => TomlLiteralKind::DateTime(TomlDateTime(token)),
            BASIC_STRING | MULTILINE_BASIC_STRING | LITERAL_STRING | MULTILINE_LITERAL_STRING => {
                TomlLiteralKind::String(TomlString(token))
            }
            _ => return None,
        })
    }

    pub fn token(&self) -> &SyntaxToken {
        match self {
            TomlLiteralKind::Boolean(literal) => literal.syntax(),
            TomlLiteralKind::Number(literal) => literal.syntax(),
            TomlLiteralKind::DateTime(literal) => literal.syntax(),
            TomlLiteralKind::String(literal) => literal.syntax(),
        }
    }
}

impl TomlBoolean {
    pub fn value(&self) -> bool {
        self.text() == "true"
    }
}

impl TomlNumber {
    pub fn is_float(&self) -> bool {
        self.0.kind() == FLOAT
    }

    /// The value of an integer literal, or `None` for floats and out of range integers.
    pub fn as_i64(&self) -> Option<i64> {
        if self.is_float() {
            return None;
        }
        let text = self.text().replace('_', "");
        let (radix, digits) = match text.get(..2) {
            Some("0x") => (16, &text[2..]),
            Some("0o") => (8, &text[2..]),
            Some("0b") => (2, &text[2..]),
            _ => (10, text.as_str()),
        };
        i64::from_str_radix(digits, radix).ok()
    }

    pub fn as_f64(&self) -> Option<f64> {
        if !self.is_float() {
            return self.as_i64().map(|value| value as f64);
        }
        let text = self.text().replace('_', "");
        let (negative, magnitude) = match text.strip_prefix('-') {
            Some(magnitude) => (true, magnitude),
            None => (false, text.strip_prefix('+').unwrap_or(&text)),
        };
        let value = match magnitude {
            "inf" => f64::INFINITY,
            "nan" => f64::NAN,
            _ => magnitude.parse().ok()?,
        };
        Some(if negative { -value } else { value })
    }
}

impl TomlString {
    pub fn is_multiline(&self) -> bool {
        matches!(
            TomlSyntaxKind::from_raw(self.0.kind()),
            Some(MULTILINE_BASIC_STRING | MULTILINE_LITERAL_STRING)
        )
    }

    fn is_basic(&self) -> bool {
        matches!(
            TomlSyntaxKind::from_raw(self.0.kind()),
            Some(BASIC_STRING | MULTILINE_BASIC_STRING)
        )
    }

    /// The range of the raw contents between the quotes, relative to the token start. For an
    /// unterminated string it extends to the end of the token.
    pub fn value_range(&self) -> TextRange {
        let text = self.text();
        let scanned = scan_string(text);
        let start = scanned.delimiter_len.min(text.len());
        let end = if scanned.terminated {
            text.len() - scanned.delimiter_len
        } else {
            text.len()
        };
        TextRange::new(
            TextSize::of(&text[..start]),
            TextSize::of(&text[..end.max(start)]),
        )
    }

    /// The string value with delimiters removed, the newline directly after an opening
    /// multiline delimiter trimmed and escapes processed. `None` if an escape is invalid.
    pub fn value(&self) -> Option<String> {
        let mut content = &self.text()[self.value_range()];
        let multiline = self.is_multiline();
        if multiline {
            content = content
                .strip_prefix('\n')
                .or_else(|| content.strip_prefix("\r\n"))
                .unwrap_or(content);
        }
        if self.is_basic() {
            unescape(content, multiline)
        } else {
            Some(content.to_owned())
        }
    }
}

fn unescape(content: &str, multiline: bool) -> Option<String> {
    let mut result = String::with_capacity(content.len());
    let mut chars = content.chars().peekable();
    while let Some(char) = chars.next() {
        if char != '\\' {
            result.push(char);
            continue;
        }
        let unescaped = match chars.next()? {
            'b' => '\u{8}',
            't' => '\t',
            'n' => '\n',
            'f' => '\u{c}',
            'r' => '\r',
            '"' => '"',
            '\\' => '\\',
            'u' => unescape_unicode(&mut chars, 4)?,
            'U' => unescape_unicode(&mut chars, 8)?,
            escaped @ (' ' | '\t' | '\r' | '\n') if multiline => {
                // A line ending backslash trims all whitespace up to the next non-whitespace
                // character, but only if a line break follows it.
                let mut line_break = escaped == '\n';
                while let Some(&next) = chars.peek() {
                    match next {
                        '\n' => line_break = true,
                        ' ' | '\t' | '\r' => {}
                        _ => break,
                    }
                    chars.next();
                }
                if !line_break {
                    return None;
                }
                continue;
            }
            _ => return None,
        };
        result.push(unescaped);
    }
    Some(result)
}

fn unescape_unicode(chars: &mut impl Iterator<Item = char>, digits: usize) -> Option<char> {
    let mut code = 0;
    for _ in 0..digits {
        code = code * 16 + chars.next()?.to_digit(16)?;
    }
    char::from_u32(code)
}
