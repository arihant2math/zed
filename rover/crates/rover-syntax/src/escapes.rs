//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/RsEscapesUtils.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/LiteralTextEscaperBase.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/SimpleMultiLineTextEscaper.kt

use rover_base::text::TextRange;

use crate::lexer::{RsEscapesLexer, TokenType, parse_string_characters, tokenize};

/// Unescapes a string escaped using Rust escaping rules.
pub fn unescape_rust(text: &str, unicode: bool, eol: bool, extended_byte: bool) -> String {
    unescape_rust_with(text, RsEscapesLexer::dummy(unicode, eol, extended_byte))
}

/// Unescapes a string escaped using the Rust escaping rules of `escapes_lexer`.
pub fn unescape_rust_with(text: &str, escapes_lexer: RsEscapesLexer) -> String {
    tokenize(text, escapes_lexer.lexer())
        .map(|(token_type, text)| match token_type {
            TokenType::ValidStringEscape => decode_escape(text),
            _ => text.to_owned(),
        })
        .collect()
}

/// Decodes `chars` using Rust escaping rules. Returns the decoded text, the offsets in `chars`
/// of every byte of it (plus its end), and whether all escapes were valid.
pub fn parse_rust_string_characters(chars: &str) -> (String, Vec<usize>, bool) {
    let mut out_chars = String::new();
    let (offsets, success) = parse_rust_string_characters_into(chars, &mut out_chars);
    (out_chars, offsets, success)
}

pub(crate) fn parse_rust_string_characters_into(
    chars: &str,
    out_chars: &mut String,
) -> (Vec<usize>, bool) {
    let mut source_offsets = vec![0; chars.len() + 1];
    let result = parse_string_characters(
        RsEscapesLexer::dummy(true, true, true).lexer(),
        chars,
        out_chars,
        &mut source_offsets,
        decode_escape,
    );
    (source_offsets, result)
}

fn decode_escape(esc: &str) -> String {
    match esc {
        "\\n" => "\n".to_owned(),
        "\\r" => "\r".to_owned(),
        "\\t" => "\t".to_owned(),
        "\\0" => "\0".to_owned(),
        "\\\\" => "\\".to_owned(),
        "\\'" => "'".to_owned(),
        "\\\"" => "\"".to_owned(),
        _ => {
            debug_assert!(esc.len() >= 2 && esc.starts_with('\\'));
            match esc.as_bytes().get(1) {
                Some(b'x') => code_point_to_string(&esc[2..]),
                Some(b'u') => code_point_to_string(&esc[3..esc.len() - 1]),
                Some(b'\r' | b'\n') => String::new(),
                _ => {
                    tracing::error!("unexpected escape: {esc:?}");
                    esc.to_owned()
                }
            }
        }
    }
}

fn code_point_to_string(hex: &str) -> String {
    let digits: String = hex.chars().filter(|&c| c != '_').collect();
    i32::from_str_radix(&digits, 16)
        .ok()
        .and_then(|code| char::from_u32(code as u32))
        .unwrap_or(char::REPLACEMENT_CHARACTER)
        .to_string()
}

/// Escapes `text` using Rust escaping rules.
pub fn escape_rust(text: &str, escape_non_printable: bool) -> String {
    let mut out = String::with_capacity(text.len());
    escape_rust_into(text, &mut out, escape_non_printable);
    out
}

pub fn escape_rust_into(text: &str, out: &mut String, escape_non_printable: bool) {
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '"' => out.push_str("\\\""),
            c if escape_non_printable && !is_printable_unicode(c) => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
}

/// Whether `c` is not a control, format, private use or separator (line/paragraph) char,
/// IntelliJ's `StringUtil.isPrintableUnicode`.
fn is_printable_unicode(c: char) -> bool {
    const FORMAT_CHARS: &[(u32, u32)] = &[
        (0x00AD, 0x00AD),
        (0x0600, 0x0605),
        (0x061C, 0x061C),
        (0x06DD, 0x06DD),
        (0x070F, 0x070F),
        (0x0890, 0x0891),
        (0x08E2, 0x08E2),
        (0x180E, 0x180E),
        (0x200B, 0x200F),
        (0x202A, 0x202E),
        (0x2060, 0x2064),
        (0x2066, 0x206F),
        (0xFEFF, 0xFEFF),
        (0xFFF9, 0xFFFB),
        (0x110BD, 0x110BD),
        (0x110CD, 0x110CD),
        (0x13430, 0x1343F),
        (0x1BCA0, 0x1BCA3),
        (0x1D173, 0x1D17A),
        (0xE0001, 0xE0001),
        (0xE0020, 0xE007F),
    ];
    const PRIVATE_USE: &[(u32, u32)] =
        &[(0xE000, 0xF8FF), (0xF0000, 0xFFFFD), (0x100000, 0x10FFFD)];
    let code = c as u32;
    let in_ranges =
        |ranges: &[(u32, u32)]| ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&code));
    !(c.is_control()
        || c == '\u{2028}'
        || c == '\u{2029}'
        || in_ranges(FORMAT_CHARS)
        || in_ranges(PRIVATE_USE))
}

/// Decodes the text of a language injection host and maps decoded offsets back to it,
/// IntelliJ's `LiteralTextEscaper`.
pub trait LiteralTextEscaper {
    /// Appends the decoded text of `host_text[range_inside_host]` to `out_chars`. Returns
    /// `false` if the text could not be fully decoded.
    fn decode(
        &mut self,
        host_text: &str,
        range_inside_host: TextRange,
        out_chars: &mut String,
    ) -> bool;

    /// The host offset of `offset_in_decoded`, `None` if it is outside the decoded text.
    fn get_offset_in_host(
        &self,
        offset_in_decoded: usize,
        range_inside_host: TextRange,
    ) -> Option<usize>;

    fn is_one_line(&self) -> bool {
        true
    }
}

/// A [`LiteralTextEscaper`] that decodes with a `parse_string_characters` function returning
/// the source offsets of the decoded bytes. See IntelliJ's `StringLiteralEscaper`.
#[derive(Debug, Clone)]
pub struct LiteralTextEscaperBase<F> {
    parse_string_characters: F,
    out_source_offsets: Option<Vec<usize>>,
}

impl<F: Fn(&str, &mut String) -> (Vec<usize>, bool)> LiteralTextEscaperBase<F> {
    pub fn new(parse_string_characters: F) -> LiteralTextEscaperBase<F> {
        LiteralTextEscaperBase {
            parse_string_characters,
            out_source_offsets: None,
        }
    }
}

impl<F: Fn(&str, &mut String) -> (Vec<usize>, bool)> LiteralTextEscaper
    for LiteralTextEscaperBase<F>
{
    fn decode(
        &mut self,
        host_text: &str,
        range_inside_host: TextRange,
        out_chars: &mut String,
    ) -> bool {
        let sub_text = range_inside_host.substring(host_text);
        let (offsets, result) = (self.parse_string_characters)(sub_text, out_chars);
        self.out_source_offsets = Some(offsets);
        result
    }

    fn get_offset_in_host(
        &self,
        offset_in_decoded: usize,
        range_inside_host: TextRange,
    ) -> Option<usize> {
        let offsets = self.out_source_offsets.as_ref()?;
        let result = *offsets.get(offset_in_decoded)?;
        let len = range_inside_host.len().raw() as usize;
        Some(result.min(len) + range_inside_host.start().raw() as usize)
    }
}

/// Decodes text into the given string, returning the source offsets of the decoded bytes and
/// whether the text was fully decoded.
pub type ParseStringCharacters = fn(&str, &mut String) -> (Vec<usize>, bool);

/// The escaper of Rust string literals.
pub fn rust_literal_text_escaper() -> LiteralTextEscaperBase<ParseStringCharacters> {
    LiteralTextEscaperBase::new(parse_rust_string_characters_into)
}

/// Same as IntelliJ's `LiteralTextEscaper.createSimple`, but multi line.
#[derive(Debug, Clone, Copy, Default)]
pub struct SimpleMultiLineTextEscaper;

impl LiteralTextEscaper for SimpleMultiLineTextEscaper {
    fn decode(
        &mut self,
        host_text: &str,
        range_inside_host: TextRange,
        out_chars: &mut String,
    ) -> bool {
        out_chars.push_str(range_inside_host.substring(host_text));
        true
    }

    fn get_offset_in_host(
        &self,
        offset_in_decoded: usize,
        range_inside_host: TextRange,
    ) -> Option<usize> {
        Some(range_inside_host.start().raw() as usize + offset_in_decoded)
    }

    fn is_one_line(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    //! Ported from intellij-rust: src/test/kotlin/org/rust/lang/utils/RsEscapesUtilsTest.kt

    use super::*;

    #[test]
    fn test_unescape_rust() {
        let cases: &[(&str, &str, bool, bool, bool)] = &[
            ("aaa", "aaa", true, true, false),
            ("aaa", "aaa", false, false, false),
            ("a\\na", "a\na", true, true, false),
            ("a\\ra", "a\ra", true, true, false),
            ("a\\ta", "a\ta", true, true, false),
            ("a\\0a", "a\0a", true, true, false),
            ("a\\'a", "a'a", true, true, false),
            ("a\\\"a", "a\"a", true, true, false),
            ("a\\\\a", "a\\a", true, true, false),
            ("a\\x20a", "a a", true, true, false),
            ("a\\x0aa", "a\na", true, true, false),
            ("a\\x0Aa", "a\na", true, true, false),
            ("foo\\\n    bar", "foobar", true, true, false),
            ("foo\\\r\n    bar", "foobar", true, true, false),
            ("foo\\\r\n    bar", "foo\\\r\n    bar", true, false, false),
            ("foo\\r\\nbar", "foo\r\nbar", true, true, false),
            (
                "\\u{0119}dw\\u{0105}rd",
                "\u{0119}dw\u{0105}rd",
                true,
                true,
                false,
            ),
            (
                "\\u{0119}dw\\u{0105}rd",
                "\\u{0119}dw\\u{0105}rd",
                false,
                true,
                false,
            ),
            ("\\u{0}", "\0", true, true, false),
            ("\\u{00}", "\0", true, true, false),
            ("\\u{000}", "\0", true, true, false),
            ("\\u{0000}", "\0", true, true, false),
            ("\\u{00000}", "\0", true, true, false),
            ("\\u{000000}", "\0", true, true, false),
            ("\\u{0000000}", "\\u{0000000}", true, true, false),
            ("\\u{00000000}", "\\u{00000000}", true, true, false),
            ("\\u{_0}", "\\u{_0}", true, true, false),
            ("\\u{0_0}", "\0", true, true, false),
            ("\\u{0___0___0}", "\0", true, true, false),
            ("\\u{}", "\\u{}", true, true, false),
            ("\\u{", "\\u{", true, true, false),
            ("\\u", "\\u", true, true, false),
            ("\\u{zzzz}", "\\u{zzzz}", true, true, false),
            ("\\xff", "\\xff", true, true, false),
            ("\\xff", "\u{ff}", true, true, true),
            ("\\u{1F600}", "\u{1F600}", true, true, false),
        ];
        for &(input, expected, unicode, eol, extended_byte) in cases {
            assert_eq!(
                unescape_rust(input, unicode, eol, extended_byte),
                expected,
                "{input:?}"
            );
        }
    }

    #[test]
    fn test_unescape_rust_with_offsets() {
        let cases: &[(&str, &str, &[usize], bool)] = &[
            ("", "", &[], true),
            ("foo", "foo", &[0, 1, 2, 3], true),
            ("a\\\"b", "a\"b", &[0, 1, 3, 4], true),
            ("a\\'b", "a'b", &[0, 1, 3, 4], true),
            ("a\\tb", "a\tb", &[0, 1, 3, 4], true),
            ("a\\nb", "a\nb", &[0, 1, 3, 4], true),
            ("a\\rb", "a\rb", &[0, 1, 3, 4], true),
            ("a\\0b", "a\0b", &[0, 1, 3, 4], true),
            ("a\\\\b", "a\\b", &[0, 1, 3, 4], true),
            ("a\\x01b", "a\u{1}b", &[0, 1, 5, 6], true),
            ("a\\x7Fb", "a\u{7f}b", &[0, 1, 5, 6], true),
            ("a\\x+1b", "a", &[0, 1, 2], false),
            ("a\\x-1b", "a", &[0, 1, 2], false),
            ("a\\u{0}b", "a\0b", &[0, 1, 6, 7], true),
            ("a\\u{001234}b", "a\u{1234}b", &[0, 1, 1, 1, 11, 12], true),
            (
                "a\\u{00_12__34}b",
                "a\u{1234}b",
                &[0, 1, 1, 1, 14, 15],
                true,
            ),
            ("a\\u{00_12__34_5}b", "a", &[0, 1, 2], false),
            ("a\\u{_00}b", "a", &[0, 1, 2], false),
            ("a\\ab", "a", &[0, 1, 2], false),
        ];
        for &(input, expected_decoded, expected_offsets, expected_success) in cases {
            let (decoded, offsets, success) = parse_rust_string_characters(input);
            assert_eq!(decoded, expected_decoded, "{input:?}");
            assert_eq!(success, expected_success, "{input:?}");
            assert_eq!(offsets.len(), input.len() + 1);
            let mut expected = expected_offsets.to_vec();
            expected.resize(offsets.len(), 0);
            assert_eq!(offsets, expected, "{input:?}");
        }
    }

    #[test]
    fn test_escape_rust() {
        let cases: &[(&str, &str, bool)] = &[
            ("aaa", "aaa", true),
            ("aaa", "aaa", false),
            ("\"", "\\\"", true),
            ("'", "\\'", true),
            ("\n", "\\n", true),
            ("\r", "\\r", true),
            ("\t", "\\t", true),
            ("\0", "\\0", true),
            ("\\", "\\\\", true),
            ("a \\", "a \\\\", false),
            ("\\\"", "\\\\\\\"", true),
            ("\\n", "\\\\n", true),
            ("\u{2}", "\\u{2}", true),
            ("\u{2}", "\u{2}", false),
            ("\u{7f}", "\\u{7f}", true),
            ("\u{200b}", "\\u{200b}", true),
            ("ё", "ё", true),
        ];
        for &(input, expected, escape_non_printable) in cases {
            assert_eq!(
                escape_rust(input, escape_non_printable),
                expected,
                "{input:?}"
            );
        }
    }

    #[test]
    fn escape_rust_round_trips() {
        for text in [
            r"a \",
            r#"[\\] [\"] [\n]"#,
            "\\\n\t'\"\0\u{200b}",
            r"\u{41}",
        ] {
            assert_eq!(
                unescape_rust(&escape_rust(text, true), true, true, true),
                text,
                "{text:?}"
            );
        }
    }

    #[test]
    fn test_literal_text_escapers() {
        let host = r#""a\nb""#;
        let range = TextRange::new(1.into(), 5.into());
        let mut escaper = rust_literal_text_escaper();
        let mut decoded = String::new();
        assert!(escaper.decode(host, range, &mut decoded));
        assert_eq!(decoded, "a\nb");
        assert_eq!(escaper.get_offset_in_host(0, range), Some(1));
        assert_eq!(escaper.get_offset_in_host(1, range), Some(2));
        assert_eq!(escaper.get_offset_in_host(2, range), Some(4));
        assert_eq!(escaper.get_offset_in_host(3, range), Some(5));
        assert_eq!(escaper.get_offset_in_host(100, range), None);
        assert!(escaper.is_one_line());

        let mut simple = SimpleMultiLineTextEscaper;
        let mut decoded = String::new();
        assert!(simple.decode(host, range, &mut decoded));
        assert_eq!(decoded, "a\\nb");
        assert_eq!(simple.get_offset_in_host(2, range), Some(3));
        assert!(!simple.is_one_line());
    }
}
