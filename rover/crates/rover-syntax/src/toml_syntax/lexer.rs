use std::sync::LazyLock;

use regex::Regex;

use super::TomlSyntaxKind::{self, *};

/// TOML tokenization depends on the syntactic position: `1.5` is a float in a value but a
/// dotted key on the left of `=`, and `[[` opens an array table only at the start of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LexMode {
    Key,
    /// Like [`LexMode::Key`], but `[[` and `]]` are single tokens.
    Header,
    Value,
}

/// Lexes the whitespace, newline or comment at the start of `text`.
pub(super) fn lex_trivia(text: &str) -> Option<(TomlSyntaxKind, usize)> {
    let bytes = text.as_bytes();
    match bytes.first()? {
        b' ' | b'\t' => Some((
            WHITESPACE,
            run_length(bytes, |byte| matches!(byte, b' ' | b'\t')),
        )),
        b'\n' | b'\r' => {
            let mut len = 0;
            while let Some(newline) = newline_length(&bytes[len..]) {
                len += newline;
            }
            (len > 0).then_some((NEWLINE, len))
        }
        b'#' => {
            let mut len = run_length(bytes, |byte| byte != b'\n');
            if bytes[..len].ends_with(b"\r") && len < bytes.len() {
                len -= 1;
            }
            Some((COMMENT, len))
        }
        _ => None,
    }
}

/// Lexes the token at the start of `text`, which must not start with trivia. Returns
/// [`TomlSyntaxKind::EOF`] for empty text.
pub(super) fn lex_token(text: &str, mode: LexMode) -> (TomlSyntaxKind, usize) {
    let bytes = text.as_bytes();
    let Some(&first) = bytes.first() else {
        return (EOF, 0);
    };
    let double = bytes.get(1) == Some(&first);
    match first {
        b'=' => (EQ, 1),
        b'.' => (DOT, 1),
        b',' => (COMMA, 1),
        b'{' => (L_CURLY, 1),
        b'}' => (R_CURLY, 1),
        b'[' if mode == LexMode::Header && double => (DOUBLE_L_BRACKET, 2),
        b'[' => (L_BRACKET, 1),
        b']' if mode == LexMode::Header && double => (DOUBLE_R_BRACKET, 2),
        b']' => (R_BRACKET, 1),
        b'"' | b'\'' => {
            let string = scan_string(text);
            (string.kind, string.len)
        }
        _ => match mode {
            LexMode::Key | LexMode::Header => match run_length(bytes, is_bare_key_byte) {
                0 => (ERROR, error_length(text)),
                len => (BARE_KEY, len),
            },
            LexMode::Value => match value_word_length(bytes) {
                0 => (ERROR, error_length(text)),
                len => (classify_value_word(&text[..len]), len),
            },
        },
    }
}

/// The shape of a string token as found by [`scan_string`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScannedString {
    pub(super) kind: TomlSyntaxKind,
    pub(super) len: usize,
    pub(super) delimiter_len: usize,
    pub(super) terminated: bool,
}

/// Scans the string starting at the beginning of `text`, which must start with a quote.
/// Single-line strings end before an unescaped newline when unterminated, multiline strings
/// extend to the end of input.
pub(super) fn scan_string(text: &str) -> ScannedString {
    let bytes = text.as_bytes();
    let quote = bytes.first().copied().unwrap_or(b'"');
    let basic = quote == b'"';
    let multiline = bytes.len() >= 3 && bytes[1] == quote && bytes[2] == quote;
    let kind = match (basic, multiline) {
        (true, false) => BASIC_STRING,
        (true, true) => MULTILINE_BASIC_STRING,
        (false, false) => LITERAL_STRING,
        (false, true) => MULTILINE_LITERAL_STRING,
    };
    let delimiter_len = if multiline { 3 } else { 1 };
    let mut index = delimiter_len;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' if basic => {
                if !multiline && newline_length(&bytes[index + 1..]).is_some() {
                    index += 1;
                    break;
                }
                index += 2;
            }
            byte if byte == quote => {
                if !multiline {
                    return ScannedString {
                        kind,
                        len: index + 1,
                        delimiter_len,
                        terminated: true,
                    };
                }
                let quotes = run_length(&bytes[index..], |byte| byte == quote);
                if quotes >= 3 {
                    // Up to two quotes directly before the closing delimiter belong to the
                    // content.
                    return ScannedString {
                        kind,
                        len: index + quotes.min(5),
                        delimiter_len,
                        terminated: true,
                    };
                }
                index += quotes;
            }
            b'\n' | b'\r' if !multiline && newline_length(&bytes[index..]).is_some() => break,
            _ => index += 1,
        }
    }
    ScannedString {
        kind,
        len: index.min(bytes.len()),
        delimiter_len,
        terminated: false,
    }
}

fn run_length(bytes: &[u8], predicate: impl Fn(u8) -> bool) -> usize {
    bytes.iter().take_while(|&&byte| predicate(byte)).count()
}

fn newline_length(bytes: &[u8]) -> Option<usize> {
    match bytes {
        [b'\n', ..] => Some(1),
        [b'\r', b'\n', ..] => Some(2),
        _ => None,
    }
}

pub(super) fn is_bare_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn is_value_word_byte(byte: u8) -> bool {
    is_bare_key_byte(byte) || matches!(byte, b'+' | b'.' | b':')
}

/// The length of the unquoted value (number, boolean or date-time) at the start of `bytes`.
fn value_word_length(bytes: &[u8]) -> usize {
    if !bytes
        .first()
        .is_some_and(|&byte| is_bare_key_byte(byte) || byte == b'+')
    {
        return 0;
    }
    let len = run_length(bytes, is_value_word_byte);
    // A date and a time may be separated by a space instead of `T`.
    let rest = &bytes[len..];
    if is_date(&bytes[..len])
        && rest.len() >= 4
        && rest[0] == b' '
        && rest[1].is_ascii_digit()
        && rest[2].is_ascii_digit()
        && rest[3] == b':'
    {
        len + 1 + run_length(&rest[1..], is_value_word_byte)
    } else {
        len
    }
}

/// The length of the unrecognized input at the start of `text`, extending up to the next
/// character that may start a token or trivia.
fn error_length(text: &str) -> usize {
    let mut chars = text.char_indices();
    chars.next();
    chars
        .find(|&(_, char)| {
            char.is_ascii()
                && (is_value_word_byte(char as u8)
                    || matches!(
                        char,
                        ' ' | '\t'
                            | '\n'
                            | '\r'
                            | '#'
                            | '='
                            | ','
                            | '['
                            | ']'
                            | '{'
                            | '}'
                            | '"'
                            | '\''
                    ))
        })
        .map_or(text.len(), |(index, _)| index)
}

fn is_date(bytes: &[u8]) -> bool {
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

static INTEGER_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:[+-]?(?:0|[1-9](?:_?[0-9])*)|0x[0-9A-Fa-f](?:_?[0-9A-Fa-f])*|0o[0-7](?:_?[0-7])*|0b[01](?:_?[01])*)$",
    )
    .expect("valid regex")
});

static FLOAT_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^[+-]?(?:(?:0|[1-9](?:_?[0-9])*)(?:\.[0-9](?:_?[0-9])*(?:[eE][+-]?[0-9](?:_?[0-9])*)?|[eE][+-]?[0-9](?:_?[0-9])*)|inf|nan)$",
    )
    .expect("valid regex")
});

static DATE_TIME_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:[0-9]{4}-[0-9]{2}-[0-9]{2}(?:[Tt ][0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]+)?(?:[Zz]|[+-][0-9]{2}:[0-9]{2})?)?|[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]+)?)$",
    )
    .expect("valid regex")
});

fn classify_value_word(word: &str) -> TomlSyntaxKind {
    if word == "true" || word == "false" {
        BOOLEAN
    } else if INTEGER_PATTERN.is_match(word) {
        INTEGER
    } else if FLOAT_PATTERN.is_match(word) {
        FLOAT
    } else if DATE_TIME_PATTERN.is_match(word) {
        DATE_TIME
    } else if word.bytes().all(is_bare_key_byte) {
        BARE_KEY
    } else {
        ERROR
    }
}
