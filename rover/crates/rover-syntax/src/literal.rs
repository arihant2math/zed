//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsLiteralKind.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/LiteralOffsets.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/MacroBraces.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsRawIdentifiers.kt

use std::borrow::Cow;

use rover_base::text::{TextRange, TextSize};
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use crate::ast_traits::AstNode;
use crate::escapes::unescape_rust_with;
use crate::generated::SyntaxKind::{self, *};
use crate::generated::nodes::RsLitExpr;
use crate::lexer::RsEscapesLexer;
use crate::names_validator::is_valid_rust_variable_identifier;
use crate::red::{SyntaxElement, SyntaxToken};
use crate::token_type::{RS_LITERALS, RS_RAW_LITERALS};

/// Stores offsets of distinguishable parts of a literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LiteralOffsets {
    pub prefix: Option<TextRange>,
    pub open_delim: Option<TextRange>,
    pub value: Option<TextRange>,
    pub close_delim: Option<TextRange>,
    pub suffix: Option<TextRange>,
}

impl LiteralOffsets {
    pub fn from_end_offsets(
        prefix_end: usize,
        open_delim_end: usize,
        value_end: usize,
        close_delim_end: usize,
        suffix_end: usize,
    ) -> LiteralOffsets {
        let prefix = make_range(0, prefix_end);
        let open_delim = make_range(prefix_end, open_delim_end);
        // An empty value is still a value provided we have an open delimiter.
        let value = make_range(open_delim_end, value_end)
            .or_else(|| open_delim.map(|_| range(open_delim_end, open_delim_end)));
        let close_delim = make_range(value_end, close_delim_end);
        let suffix = make_range(close_delim_end, suffix_end);
        LiteralOffsets {
            prefix,
            open_delim,
            value,
            close_delim,
            suffix,
        }
    }
}

fn range(start: usize, end: usize) -> TextRange {
    TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32))
}

fn make_range(start: usize, end: usize) -> Option<TextRange> {
    (end > start).then(|| range(start, end))
}

/// A literal token, classified by kind.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsLiteralKind {
    /// The literal's token type, one of [`RS_LITERALS`].
    pub element_type: SyntaxKind,
    pub text: SmolStr,
    pub kind: RsLiteralKindKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsLiteralKindKind {
    Boolean,
    Integer,
    Float,
    String { is_byte: bool, is_c_str: bool },
    Char { is_byte: bool },
}

const INTEGER_SUFFIXES: &[&str] = &[
    "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "u128", "i128", "isize", "usize",
];
const FLOAT_SUFFIXES: &[&str] = &["f32", "f64"];

impl RsLiteralKind {
    pub fn from_token(element_type: SyntaxKind, text: impl Into<SmolStr>) -> Option<RsLiteralKind> {
        let kind = match element_type {
            BOOL_LITERAL => RsLiteralKindKind::Boolean,
            INTEGER_LITERAL => RsLiteralKindKind::Integer,
            FLOAT_LITERAL => RsLiteralKindKind::Float,
            STRING_LITERAL | RAW_STRING_LITERAL => RsLiteralKindKind::String {
                is_byte: false,
                is_c_str: false,
            },
            BYTE_STRING_LITERAL | RAW_BYTE_STRING_LITERAL => RsLiteralKindKind::String {
                is_byte: true,
                is_c_str: false,
            },
            CSTRING_LITERAL | RAW_CSTRING_LITERAL => RsLiteralKindKind::String {
                is_byte: false,
                is_c_str: true,
            },
            CHAR_LITERAL => RsLiteralKindKind::Char { is_byte: false },
            BYTE_LITERAL => RsLiteralKindKind::Char { is_byte: true },
            _ => return None,
        };
        Some(RsLiteralKind {
            element_type,
            text: text.into(),
            kind,
        })
    }

    pub fn from_syntax_token(token: &SyntaxToken) -> Option<RsLiteralKind> {
        RsLiteralKind::from_token(SyntaxKind::from_raw(token.kind())?, token.text())
    }

    /// The offsets of the literal parts; `None` for boolean literals.
    pub fn offsets(&self) -> Option<LiteralOffsets> {
        match self.kind {
            RsLiteralKindKind::Boolean => None,
            RsLiteralKindKind::Integer | RsLiteralKindKind::Float => {
                Some(offsets_for_number(&self.text))
            }
            RsLiteralKindKind::String { .. } | RsLiteralKindKind::Char { .. } => {
                Some(offsets_for_text(self.element_type, &self.text))
            }
        }
    }

    pub fn suffix(&self) -> Option<&str> {
        Some(self.offsets()?.suffix?.substring(&self.text))
    }

    pub fn valid_suffixes(&self) -> &'static [&'static str] {
        match self.kind {
            RsLiteralKindKind::Integer => INTEGER_SUFFIXES,
            RsLiteralKindKind::Float => FLOAT_SUFFIXES,
            _ => &[],
        }
    }

    fn value_text(&self) -> Option<&str> {
        Some(self.offsets()?.value?.substring(&self.text))
    }

    /// The value of a boolean literal.
    pub fn boolean_value(&self) -> Option<bool> {
        matches!(self.kind, RsLiteralKindKind::Boolean).then(|| self.text == "true")
    }

    /// The value of an integer literal, `None` if it doesn't fit into `i64`.
    pub fn integer_value(&self) -> Option<i64> {
        if self.kind != RsLiteralKindKind::Integer {
            return None;
        }
        let text_value = self.value_text()?;
        let (start, radix) = match text_value.get(..2) {
            Some("0x") => (2, 16),
            Some("0o") => (2, 8),
            Some("0b") => (2, 2),
            _ => (0, 10),
        };
        let clean_text_value: String = text_value[start..].chars().filter(|&c| c != '_').collect();
        i64::from_str_radix(&clean_text_value, radix).ok()
    }

    /// The value of a float literal.
    pub fn float_value(&self) -> Option<f64> {
        if self.kind != RsLiteralKindKind::Float {
            return None;
        }
        let text: String = self.value_text()?.chars().filter(|&c| c != '_').collect();
        text.parse().ok()
    }

    /// The text between the quotes of a string literal, without unescaping.
    pub fn raw_value(&self) -> Option<&str> {
        match self.kind {
            RsLiteralKindKind::String { .. } => self.value_text(),
            _ => None,
        }
    }

    /// The unescaped value of a string or char literal.
    pub fn text_value(&self) -> Option<String> {
        match self.kind {
            RsLiteralKindKind::String { .. }
                if RS_RAW_LITERALS.contains(self.element_type.raw()) =>
            {
                self.raw_value().map(str::to_owned)
            }
            RsLiteralKindKind::String { .. } | RsLiteralKindKind::Char { .. } => {
                let escapes_lexer = RsEscapesLexer::of(self.element_type)?;
                Some(unescape_rust_with(self.value_text()?, escapes_lexer))
            }
            _ => None,
        }
    }

    /// Whether a string or char literal misses one of its quotes.
    pub fn has_unpaired_quotes(&self) -> bool {
        match self.kind {
            RsLiteralKindKind::String { .. } | RsLiteralKindKind::Char { .. } => {
                self.offsets().is_none_or(|offsets| {
                    offsets.open_delim.is_none() || offsets.close_delim.is_none()
                })
            }
            _ => false,
        }
    }
}

pub trait RsLitExprExt {
    fn kind(&self) -> Option<RsLiteralKind>;
}

impl RsLitExprExt for RsLitExpr {
    fn kind(&self) -> Option<RsLiteralKind> {
        self.syntax()
            .children_with_tokens()
            .filter_map(|element| match element {
                SyntaxElement::Token(token) => Some(token),
                SyntaxElement::Node(_) => None,
            })
            .find(|token| RS_LITERALS.contains(token.kind()))
            .and_then(|token| RsLiteralKind::from_syntax_token(&token))
    }
}

pub fn offsets_for_number(text: &str) -> LiteralOffsets {
    let (start, digits) = match text.get(..2) {
        Some("0b") => (2, "01"),
        Some("0o") => (2, "012345678"),
        Some("0x") => (2, "0123456789abcdefABCDEF"),
        _ => (0, "0123456789"),
    };
    let mut has_exponent = false;
    for (i, ch) in text[start..].char_indices() {
        if !has_exponent && matches!(ch, 'e' | 'E') {
            has_exponent = true;
        } else if !digits.contains(ch) && !"+-_.".contains(ch) {
            return LiteralOffsets {
                value: Some(range(0, i + start)),
                suffix: Some(range(i + start, text.len())),
                ..LiteralOffsets::default()
            };
        }
    }
    LiteralOffsets {
        value: Some(range(0, text.len())),
        ..LiteralOffsets::default()
    }
}

pub fn offsets_for_text(element_type: SyntaxKind, text: &str) -> LiteralOffsets {
    if RS_RAW_LITERALS.contains(element_type.raw()) {
        return offsets_for_raw_text(text);
    }
    let quote = match element_type {
        BYTE_LITERAL | CHAR_LITERAL => b'\'',
        _ => b'"',
    };
    let bytes = text.as_bytes();
    let prefix_end = locate_prefix(text);
    let open_delim_end = do_locate(text, prefix_end, |it| it + 1);
    let value_end = do_locate(text, open_delim_end, |start| {
        let mut escape = false;
        for (i, &ch) in bytes[start..].iter().enumerate() {
            if escape {
                escape = false;
            } else if ch == b'\\' {
                escape = true;
            } else if ch == quote {
                return start + i;
            }
        }
        text.len()
    });
    let close_delim_end = do_locate(text, value_end, |it| it + 1);
    LiteralOffsets::from_end_offsets(
        prefix_end,
        open_delim_end,
        value_end,
        close_delim_end,
        text.len(),
    )
}

fn offsets_for_raw_text(text: &str) -> LiteralOffsets {
    let bytes = text.as_bytes();
    let text_length = text.len();
    let prefix_end = locate_prefix(text);
    let hashes = bytes[prefix_end..]
        .iter()
        .take_while(|&&b| b == b'#')
        .count();
    let open_delim_end = do_locate(text, prefix_end, |it| it + 1 + hashes);
    let value_end = do_locate(text, open_delim_end, |start| {
        (start..text_length)
            .find(|&i| {
                i + hashes < text_length
                    && bytes[i] == b'"'
                    && bytes[i + 1..i + 1 + hashes].iter().all(|&b| b == b'#')
            })
            .unwrap_or(text_length)
    });
    let close_delim_end = do_locate(text, value_end, |it| it + 1 + hashes);
    LiteralOffsets::from_end_offsets(
        prefix_end,
        open_delim_end,
        value_end,
        close_delim_end,
        text_length,
    )
}

fn locate_prefix(text: &str) -> usize {
    text.char_indices()
        .find(|&(_, ch)| !ch.is_alphabetic())
        .map_or(text.len(), |(i, _)| i)
}

fn do_locate(text: &str, start: usize, locator: impl FnOnce(usize) -> usize) -> usize {
    if start >= text.len() {
        start
    } else {
        locator(start).min(text.len())
    }
}

/// The kind of brackets surrounding a macro call body or a token tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MacroBraces {
    #[serde(rename = "Parenthesis")]
    Parens,
    #[serde(rename = "Bracket")]
    Bracks,
    #[serde(rename = "Brace")]
    Braces,
}

impl MacroBraces {
    pub fn open_text(self) -> &'static str {
        match self {
            MacroBraces::Parens => "(",
            MacroBraces::Bracks => "[",
            MacroBraces::Braces => "{",
        }
    }

    pub fn close_text(self) -> &'static str {
        match self {
            MacroBraces::Parens => ")",
            MacroBraces::Bracks => "]",
            MacroBraces::Braces => "}",
        }
    }

    pub fn open_token(self) -> SyntaxKind {
        match self {
            MacroBraces::Parens => LPAREN,
            MacroBraces::Bracks => LBRACK,
            MacroBraces::Braces => LBRACE,
        }
    }

    pub fn close_token(self) -> SyntaxKind {
        match self {
            MacroBraces::Parens => RPAREN,
            MacroBraces::Bracks => RBRACK,
            MacroBraces::Braces => RBRACE,
        }
    }

    pub fn wrap(self, text: &str) -> String {
        format!("{}{text}{}", self.open_text(), self.close_text())
    }

    pub fn needs_semicolon(self) -> bool {
        self != MacroBraces::Braces
    }

    pub fn from_token(token: SyntaxKind) -> Option<MacroBraces> {
        match token {
            LPAREN | RPAREN => Some(MacroBraces::Parens),
            LBRACK | RBRACK => Some(MacroBraces::Bracks),
            LBRACE | RBRACE => Some(MacroBraces::Braces),
            _ => None,
        }
    }

    pub fn from_open_token(token: SyntaxKind) -> Option<MacroBraces> {
        match token {
            LPAREN => Some(MacroBraces::Parens),
            LBRACK => Some(MacroBraces::Bracks),
            LBRACE => Some(MacroBraces::Braces),
            _ => None,
        }
    }

    /// # Panics
    ///
    /// Panics if `token` is not a brace.
    pub fn from_token_or_fail(token: SyntaxKind) -> MacroBraces {
        MacroBraces::from_token(token)
            .unwrap_or_else(|| panic!("Given token is not a brace: {token:?}"))
    }
}

pub const RS_RAW_PREFIX: &str = "r#";

const CAN_NOT_BE_ESCAPED: &[&str] = &["self", "super", "crate", "Self"];

pub fn can_be_escaped(name: &str) -> bool {
    !CAN_NOT_BE_ESCAPED.contains(&name)
        && !CAN_NOT_BE_ESCAPED.iter().any(|keyword| {
            name.strip_prefix(keyword)
                .is_some_and(|rest| rest.starts_with("::"))
        })
}

pub fn unescape_identifier(name: &str) -> &str {
    name.strip_prefix(RS_RAW_PREFIX).unwrap_or(name)
}

pub fn escape_identifier_if_needed(name: &str) -> Cow<'_, str> {
    if is_valid_rust_variable_identifier(name) || !can_be_escaped(name) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(format!("{RS_RAW_PREFIX}{name}"))
    }
}

/// The text of `element`, with the `r#` prefix removed from identifiers.
pub fn unescaped_text(element: &SyntaxElement) -> String {
    let text = element.text();
    if element.kind() == IDENTIFIER.raw() {
        unescape_identifier(&text).to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    //! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsLiteralOffsetsTest.kt
    //! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/LiteralOffsetsTestBase.kt
    //! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsNumericLiteralValueTest.kt

    use super::*;

    /// `text` is split into prefix, open delimiter, value, close delimiter and suffix by `|`.
    fn check_offsets(text: &str, offsets: impl Fn(&str) -> LiteralOffsets) {
        let parts: Vec<&str> = text.split('|').collect();
        assert_eq!(parts.len(), 5);
        let prefix_end = parts[0].len();
        let open_delim_end = prefix_end + parts[1].len();
        let value_end = open_delim_end + parts[2].len();
        let close_delim_end = value_end + parts[3].len();
        let suffix_end = close_delim_end + parts[4].len();
        let expected = LiteralOffsets::from_end_offsets(
            prefix_end,
            open_delim_end,
            value_end,
            close_delim_end,
            suffix_end,
        );
        assert_eq!(offsets(&text.replace('|', "")), expected, "{text}");
    }

    #[test]
    fn test_numeric_literal_offsets() {
        for text in [
            "||123||i32",
            "||0||u",
            "||0||",
            "||-12||f32",
            "||-12.124||f32",
            "||1.0e10||",
            "||1.0e||",
            "||1.0e||e",
            "||0xABC||",
            "||0xABC||i64",
            "||2.||",
            "||0x||",
            "||1_______||",
            "||1_______||i32",
        ] {
            check_offsets(text, offsets_for_number);
        }
    }

    #[test]
    fn test_string_literal_offsets() {
        let cases = [
            (CHAR_LITERAL, "|'|a|'|suf"),
            (BYTE_LITERAL, "b|'|a|'|"),
            (BYTE_LITERAL, "b|'|a|'|suf"),
            (CHAR_LITERAL, "|'|a||"),
            (CHAR_LITERAL, "|'||'|"),
            (CHAR_LITERAL, r"|'|\\|'|"),
            (CHAR_LITERAL, r"|'|\'||"),
            (CHAR_LITERAL, "|'||'|a"),
            (CHAR_LITERAL, r"|'|\\|'|a"),
            (CHAR_LITERAL, r"|'|\'a||"),
            (CHAR_LITERAL, r"|'|\\\'a||"),
            (STRING_LITERAL, r#"|"|a\"b|"|"#),
            (BYTE_STRING_LITERAL, r#"b|"|a|"|"#),
            (CSTRING_LITERAL, r#"c|"|a|"|"#),
        ];
        for (kind, text) in cases {
            check_offsets(text, |text| offsets_for_text(kind, text));
        }
    }

    #[test]
    fn test_raw_string_literal_offsets() {
        let cases = [
            (RAW_STRING_LITERAL, "r|\"|a|\"|suf"),
            (RAW_BYTE_STRING_LITERAL, "br|\"|a|\"|suf"),
            (RAW_STRING_LITERAL, "r|\"|a|\"|"),
            (RAW_STRING_LITERAL, "r|###\"|aaa||"),
            (RAW_STRING_LITERAL, "r|###\"|aaa\"##||"),
            (RAW_STRING_LITERAL, "r|###\"||\"###|"),
            (RAW_STRING_LITERAL, "r|###\"|a\"##a|\"###|s"),
            (RAW_CSTRING_LITERAL, "cr|#\"|a|\"#|"),
        ];
        for (kind, text) in cases {
            check_offsets(text, |text| offsets_for_text(kind, text));
        }
    }

    fn literal(kind: SyntaxKind, text: &str) -> RsLiteralKind {
        RsLiteralKind::from_token(kind, text).unwrap()
    }

    #[test]
    fn test_numeric_literal_value() {
        let cases = [
            ("1.0", 1.0),
            ("1.0_1", 1.01),
            ("2.4e8", 2.4e8),
            ("10_E-6", 10e-6),
            ("9.", 9.0),
        ];
        for (text, expected) in cases {
            assert_eq!(
                literal(FLOAT_LITERAL, text).float_value(),
                Some(expected),
                "{text}"
            );
        }
        assert_eq!(literal(FLOAT_LITERAL, "1.5f32").suffix(), Some("f32"));
        assert_eq!(literal(INTEGER_LITERAL, "42").integer_value(), Some(42));
        assert_eq!(
            literal(INTEGER_LITERAL, "1_000u32").integer_value(),
            Some(1000)
        );
        assert_eq!(literal(INTEGER_LITERAL, "1_000u32").suffix(), Some("u32"));
        assert_eq!(literal(INTEGER_LITERAL, "0xff").integer_value(), Some(255));
        assert_eq!(literal(INTEGER_LITERAL, "0o17").integer_value(), Some(15));
        assert_eq!(
            literal(INTEGER_LITERAL, "0b1010_i8").integer_value(),
            Some(10)
        );
        assert_eq!(
            literal(INTEGER_LITERAL, "99999999999999999999").integer_value(),
            None
        );
        assert_eq!(literal(INTEGER_LITERAL, "1").valid_suffixes().len(), 12);
        assert_eq!(
            literal(FLOAT_LITERAL, "1.0").valid_suffixes(),
            ["f32", "f64"]
        );
        assert_eq!(literal(BOOL_LITERAL, "true").boolean_value(), Some(true));
        assert_eq!(literal(BOOL_LITERAL, "false").boolean_value(), Some(false));
        assert_eq!(literal(BOOL_LITERAL, "true").offsets(), None);
        assert_eq!(RsLiteralKind::from_token(IDENTIFIER, "x"), None);
    }

    #[test]
    fn test_numeric_literal_value_fuzzy() {
        let chars: Vec<char> = "0123456789abcdefABCDEFxo._eE-+".chars().collect();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..10000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let length = (seed % 10) as usize;
            let text: String = (0..length)
                .map(|i| chars[((seed >> (i * 5)) % chars.len() as u64) as usize])
                .collect();
            literal(FLOAT_LITERAL, &text).float_value();
            literal(INTEGER_LITERAL, &text).integer_value();
        }
    }

    #[test]
    fn test_text_literal_values() {
        assert_eq!(
            literal(STRING_LITERAL, r#""a\nb""#).text_value().as_deref(),
            Some("a\nb")
        );
        assert_eq!(
            literal(STRING_LITERAL, r#""a\nb""#).raw_value(),
            Some(r"a\nb")
        );
        assert_eq!(
            literal(RAW_STRING_LITERAL, r##"r#"a\nb"#"##)
                .text_value()
                .as_deref(),
            Some(r"a\nb")
        );
        assert_eq!(
            literal(BYTE_STRING_LITERAL, r#"b"\xff""#)
                .text_value()
                .as_deref(),
            Some("\u{ff}")
        );
        assert_eq!(
            literal(CHAR_LITERAL, r"'\u{1F600}'")
                .text_value()
                .as_deref(),
            Some("\u{1F600}")
        );
        assert_eq!(
            literal(BYTE_LITERAL, r"b'\''").text_value().as_deref(),
            Some("'")
        );
        assert_eq!(
            literal(CHAR_LITERAL, "'a'").kind,
            RsLiteralKindKind::Char { is_byte: false }
        );
        assert_eq!(
            literal(RAW_CSTRING_LITERAL, r#"cr"x""#).kind,
            RsLiteralKindKind::String {
                is_byte: false,
                is_c_str: true
            }
        );
        assert!(!literal(STRING_LITERAL, r#""a""#).has_unpaired_quotes());
        assert!(literal(STRING_LITERAL, r#""a"#).has_unpaired_quotes());
        assert!(literal(CHAR_LITERAL, "'").has_unpaired_quotes());
        assert!(!literal(INTEGER_LITERAL, "1").has_unpaired_quotes());
        assert_eq!(literal(STRING_LITERAL, r#""a"suf"#).suffix(), Some("suf"));
    }

    #[test]
    fn test_macro_braces() {
        assert_eq!(MacroBraces::from_token(RBRACK), Some(MacroBraces::Bracks));
        assert_eq!(MacroBraces::from_open_token(RBRACK), None);
        assert_eq!(
            MacroBraces::from_open_token(LBRACE),
            Some(MacroBraces::Braces)
        );
        assert_eq!(MacroBraces::Parens.wrap("a, b"), "(a, b)");
        assert!(MacroBraces::Bracks.needs_semicolon());
        assert!(!MacroBraces::Braces.needs_semicolon());
        assert_eq!(
            MacroBraces::from_token_or_fail(LPAREN).close_token(),
            RPAREN
        );
        assert_eq!(
            serde_json::to_string(&MacroBraces::Parens).unwrap(),
            "\"Parenthesis\""
        );
        assert_eq!(
            serde_json::from_str::<MacroBraces>("\"Brace\"").unwrap(),
            MacroBraces::Braces
        );
    }

    #[test]
    fn test_raw_identifiers() {
        assert_eq!(unescape_identifier("r#match"), "match");
        assert_eq!(unescape_identifier("foo"), "foo");
        assert_eq!(escape_identifier_if_needed("match"), "r#match");
        assert_eq!(escape_identifier_if_needed("foo"), "foo");
        assert_eq!(escape_identifier_if_needed("self"), "self");
        assert_eq!(escape_identifier_if_needed("crate::foo"), "crate::foo");
        assert!(can_be_escaped("fn"));
        assert!(!can_be_escaped("Self"));
        assert!(!can_be_escaped("super::bar"));
    }
}
