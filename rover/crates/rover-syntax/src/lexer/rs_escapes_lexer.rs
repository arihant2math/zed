//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/lexer/RsEscapesLexer.kt

use crate::generated::SyntaxKind::{self, *};
use crate::lexer::{LexerBaseEx, LexerBaseExImpl, TokenType, esc, is_whitespace_char};
use crate::token_set::TokenSet;

const BYTE_ESCAPE_LENGTH: usize = "\\x00".len();
const UNICODE_ESCAPE_MIN_LENGTH: usize = "\\u{0}".len();
const UNICODE_ESCAPE_MAX_LENGTH: usize = "\\u{000000}".len();

/// Performs lexical analysis of Rust byte/char/string/byte string literals using Rust
/// character escaping rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsEscapesLexer {
    pub default_token: SyntaxKind,
    pub unicode: bool,
    pub eol: bool,
    pub extended_byte: bool,
}

/// The set of literal kinds accepted by [`RsEscapesLexer::of`].
pub const ESCAPABLE_LITERALS_TOKEN_SET: TokenSet = TokenSet::new(&[
    BYTE_LITERAL.raw(),
    CHAR_LITERAL.raw(),
    STRING_LITERAL.raw(),
    BYTE_STRING_LITERAL.raw(),
    CSTRING_LITERAL.raw(),
]);

impl RsEscapesLexer {
    /// The escapes lexer suitable for the literal kind `token_type`, or `None` if the kind is
    /// not in [`ESCAPABLE_LITERALS_TOKEN_SET`].
    pub fn of(token_type: SyntaxKind) -> Option<RsEscapesLexer> {
        let lexer = |unicode, eol, extended_byte| RsEscapesLexer {
            default_token: token_type,
            unicode,
            eol,
            extended_byte,
        };
        Some(match token_type {
            BYTE_LITERAL => lexer(false, false, true),
            CHAR_LITERAL => lexer(true, false, false),
            BYTE_STRING_LITERAL => lexer(false, true, true),
            CSTRING_LITERAL => lexer(true, true, true),
            STRING_LITERAL => lexer(true, true, false),
            _ => return None,
        })
    }

    /// An escapes lexer for situations when there is no need to care about token types.
    pub fn dummy(unicode: bool, eol: bool, extended_byte: bool) -> RsEscapesLexer {
        RsEscapesLexer {
            default_token: STRING_LITERAL,
            unicode,
            eol,
            extended_byte,
        }
    }

    pub fn lexer<'a>(self) -> LexerBaseEx<'a, RsEscapesLexer> {
        LexerBaseEx::new(self)
    }

    fn is_valid_byte_escape(buffer: &str, start: usize, end: usize, extended: bool) -> bool {
        end - start == BYTE_ESCAPE_LENGTH
            && buffer[start..].starts_with("\\x")
            && test_codepoint_range(buffer, start + 2, end, if extended { 0xff } else { 0x7f })
    }

    fn is_valid_unicode_escape(buffer: &str, start: usize, end: usize) -> bool {
        let text = &buffer[start..end];
        (UNICODE_ESCAPE_MIN_LENGTH..=UNICODE_ESCAPE_MAX_LENGTH)
            .contains(&text.chars().filter(|&c| c != '_').count())
            && text.starts_with("\\u{")
            && text.ends_with('}')
            && test_codepoint_range(buffer, start + 3, end - 1, 0x10ffff)
    }
}

fn test_codepoint_range(buffer: &str, start: usize, end: usize, max: i32) -> bool {
    let Some(range) = buffer.get(start..end) else {
        return false;
    };
    if range.starts_with('_') {
        return false;
    }
    let digits: String = range.chars().filter(|&c| c != '_').collect();
    i32::from_str_radix(&digits, 16).is_ok_and(|value| value <= max)
}

impl LexerBaseExImpl for RsEscapesLexer {
    type TokenType = TokenType;

    fn determine_token_type(
        &self,
        buffer: &str,
        token_start: usize,
        token_end: usize,
    ) -> Option<TokenType> {
        // We're at the end of the string token => finish lexing
        if token_start >= token_end {
            return None;
        }
        let bytes = buffer.as_bytes();
        // We're not inside escape sequence
        if bytes[token_start] != b'\\' {
            return Some(TokenType::Rust(self.default_token));
        }
        // \ is at the end of the string token
        if token_start + 1 >= token_end {
            return Some(TokenType::InvalidCharacterEscape);
        }
        Some(match bytes[token_start + 1] {
            b'u' => {
                if !self.unicode {
                    TokenType::InvalidCharacterEscape
                } else if Self::is_valid_unicode_escape(buffer, token_start, token_end) {
                    TokenType::ValidStringEscape
                } else {
                    TokenType::InvalidUnicodeEscape
                }
            }
            b'x' => esc(Self::is_valid_byte_escape(
                buffer,
                token_start,
                token_end,
                self.extended_byte,
            )),
            b'\r' | b'\n' => esc(self.eol),
            b'n' | b'r' | b't' | b'0' | b'\\' | b'\'' | b'"' => TokenType::ValidStringEscape,
            _ => TokenType::InvalidCharacterEscape,
        })
    }

    fn locate_token(&self, buffer: &str, start: usize, buffer_end: usize) -> usize {
        if start >= buffer_end {
            return start;
        }
        let bytes = &buffer.as_bytes()[..buffer_end];
        if bytes[start] != b'\\' {
            return bytes[start + 1..]
                .iter()
                .position(|&b| b == b'\\')
                .map_or(buffer_end, |index| start + 1 + index);
        }
        let i = start + 1;
        if i >= buffer_end {
            return buffer_end;
        }
        match bytes[i] {
            b'x' => {
                if bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit) {
                    return if bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit) {
                        i + 2 + 1
                    } else {
                        i + 1 + 1
                    };
                }
            }
            b'u' => {
                if bytes.get(i + 1) == Some(&b'{') {
                    return bytes[i + 1..]
                        .iter()
                        .position(|&b| b == b'}')
                        .map_or(buffer_end, |index| i + 1 + index + 1);
                }
            }
            b'\r' | b'\n' => {
                let mut j = i;
                while j < buffer_end && is_whitespace_char(bytes[j] as char) {
                    j += 1;
                }
                return j;
            }
            _ => {}
        }
        // The escaped char may be multi-byte.
        i + buffer[i..buffer_end]
            .chars()
            .next()
            .map_or(1, char::len_utf8)
    }
}
