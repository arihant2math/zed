//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/lexer/EscapeUtils.kt

use crate::lexer::{Lexer, TokenType, tokenize};

pub fn esc(test: bool) -> TokenType {
    if test {
        TokenType::ValidStringEscape
    } else {
        TokenType::InvalidCharacterEscape
    }
}

/// Determines if the char is a whitespace character.
pub fn is_whitespace_char(c: char) -> bool {
    matches!(c, ' ' | '\r' | '\n' | '\t')
}

/// Decodes `chars` into `out_chars`, obeying the escaping rules of `lexer` and decoding valid
/// escapes with `decoder`.
///
/// `source_offsets[i]` receives the offset in `chars` that byte `i` of the decoded text
/// (relative to the initial length of `out_chars`) comes from; one extra entry maps the end of
/// the decoded text; entries past it are left untouched. Returns `false` on the first invalid
/// escape.
pub fn parse_string_characters<'a, L: Lexer<'a, TokenType = TokenType>>(
    lexer: L,
    chars: &'a str,
    out_chars: &mut String,
    source_offsets: &mut Vec<usize>,
    decoder: impl Fn(&str) -> String,
) -> bool {
    let out_offset = out_chars.len();
    let set_offset = |offsets: &mut Vec<usize>, at: usize, value: usize| {
        if offsets.len() <= at {
            offsets.resize(at + 1, 0);
        }
        offsets[at] = value;
    };
    let mut index = 0;
    for (token_type, text) in tokenize(chars, lexer) {
        let decoded_len = out_chars.len() - out_offset;
        set_offset(source_offsets, decoded_len, index);
        set_offset(source_offsets, decoded_len + 1, index + 1);
        match token_type {
            TokenType::ValidStringEscape => {
                let decoded = decoder(text);
                for i in 0..decoded.len() {
                    set_offset(source_offsets, decoded_len + i, index);
                }
                out_chars.push_str(&decoded);
                index += text.len();
            }
            TokenType::InvalidCharacterEscape | TokenType::InvalidUnicodeEscape => return false,
            TokenType::Rust(_) => {
                out_chars.push_str(text);
                for i in 0..text.len() {
                    set_offset(source_offsets, decoded_len + i, index);
                    index += 1;
                }
            }
        }
    }
    let decoded_len = out_chars.len() - out_offset;
    set_offset(source_offsets, decoded_len, index);
    true
}
