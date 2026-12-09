//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/lexer/RsLexingTestCase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/lexer/RsEscapesLexerTestCase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/lexer/RsHighlightingLexingTestCase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/lexer/RsRestartLexingTestCase.kt

use super::*;
use crate::generated::SyntaxKind::{self, *};

fn token_type_name(token_type: TokenType) -> &'static str {
    match token_type {
        TokenType::Rust(kind) => kind.debug_name(),
        TokenType::ValidStringEscape => "VALID_STRING_ESCAPE_TOKEN",
        TokenType::InvalidCharacterEscape => "INVALID_CHARACTER_ESCAPE_TOKEN",
        TokenType::InvalidUnicodeEscape => "INVALID_UNICODE_ESCAPE_TOKEN",
    }
}

/// IntelliJ's `LexerTestCase.printTokens`.
fn print_tokens<'a, L: Lexer<'a>>(
    text: &'a str,
    lexer: L,
    name: impl Fn(L::TokenType) -> &'static str,
) -> String {
    tokenize(text, lexer)
        .map(|(token_type, token_text)| {
            format!(
                "{} ('{}')\n",
                name(token_type),
                token_text.replace('\n', "\\n")
            )
        })
        .collect()
}

fn check_golden<'a, L: Lexer<'a>>(
    source: &'a str,
    expected: &str,
    lexer: L,
    name: impl Fn(L::TokenType) -> &'static str,
) {
    let actual = print_tokens(source, lexer, name);
    let expected_lines: Vec<&str> = expected.trim_end().lines().collect();
    let actual_lines: Vec<&str> = actual.trim_end().lines().collect();
    assert_eq!(expected_lines, actual_lines);
}

macro_rules! lexer_golden_tests {
    ($($name:ident => $file:literal,)*) => {$(
        #[test]
        fn $name() {
            let source = include_str!(concat!("test_data/", $file, ".rs")).replace("\r\n", "\n");
            let expected = include_str!(concat!("test_data/", $file, ".txt"));
            check_golden(source.trim(), expected, RsLexer::default(), SyntaxKind::debug_name);
        }
    )*};
}

lexer_golden_tests! {
    test_comments => "comments",
    test_shebang => "shebang",
    test_shebang_1 => "shebang_1",
    test_shebang_2 => "shebang_2",
    test_shebang_3 => "shebang_3",
    test_shebang_4 => "shebang_4",
    test_numbers => "numbers",
    test_identifiers => "identifiers",
    test_char_literals => "char_literals",
    test_string_literals => "string_literals",
    test_byte_literals => "byte_literals",
    test_c_string_literals => "c_string_literals",
    test_invalid_escape => "invalid_escape",
    test_doc_comment_merging => "doc_comment_merging",
    test_keywords => "keywords",
}

macro_rules! escapes_golden_tests {
    ($($name:ident => $file:literal, $kind:expr;)*) => {$(
        #[test]
        fn $name() {
            let source = include_str!(concat!("test_data/escapes/", $file, ".rs")).replace("\r\n", "\n");
            let expected = include_str!(concat!("test_data/escapes/", $file, ".txt"));
            let lexer = RsEscapesLexer::of($kind).unwrap().lexer();
            check_golden(source.trim(), expected, lexer, token_type_name);
        }
    )*};
}

escapes_golden_tests! {
    test_short_byte_escapes => "short_byte_escapes", STRING_LITERAL;
    test_long_byte_escapes => "long_byte_escapes", STRING_LITERAL;
    test_extended_byte_escapes => "extended_byte_escapes", BYTE_STRING_LITERAL;
    test_sample_unicode_escapes => "sample_unicode_escapes", STRING_LITERAL;
    test_variable_length_unicode_escapes => "variable_length_unicode_escapes", STRING_LITERAL;
    test_invalid_short_byte_escapes => "invalid_short_byte_escapes", STRING_LITERAL;
    test_invalid_long_byte_escapes => "invalid_long_byte_escapes", STRING_LITERAL;
    test_invalid_unicode_escapes => "invalid_unicode_escapes", STRING_LITERAL;
    test_mixed => "mixed", STRING_LITERAL;
    test_mixed_quoted => "mixed_quoted", STRING_LITERAL;
    test_underscore_in_unicode_escapes => "underscore_in_unicode_escapes", STRING_LITERAL;
}

#[test]
fn test_escapes_fuzzy() {
    let chars: Vec<char> = "\\xu\"vnrt0'".chars().collect();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    for kind in ESCAPABLE_LITERALS_TOKEN_SET.iter() {
        let escapes = RsEscapesLexer::of(SyntaxKind::from_raw(kind).unwrap()).unwrap();
        for _ in 0..10000 {
            let length = next(10);
            let literal: String = (0..length).map(|_| chars[next(chars.len())]).collect();
            let consumed: usize = tokenize(&literal, escapes.lexer())
                .map(|(_, text)| text.len())
                .sum();
            assert_eq!(consumed, literal.len(), "{literal:?}");
        }
    }
}

macro_rules! highlighting_golden_tests {
    ($($name:ident => $file:literal,)*) => {$(
        #[test]
        fn $name() {
            let source = include_str!(concat!("test_data/highlighting/", $file, ".rs")).replace("\r\n", "\n");
            let expected = include_str!(concat!("test_data/highlighting/", $file, ".txt"));
            check_golden(source.trim(), expected, RsHighlightingLexer::default(), token_type_name);
        }
    )*};
}

highlighting_golden_tests! {
    test_highlighting_eol => "eol",
    test_highlighting_raw_literals => "raw_literals",
}

/// Lexing restarted at any token boundary produces the same tokens as lexing from the start.
fn check_restart(text: &str) {
    let full: Vec<Token> = RsLexer::new(text).collect();
    for (index, token) in full.iter().enumerate() {
        let start = token.range.start().raw() as usize;
        let mut restarted = RsLexer::default();
        restarted.start(text, start, text.len(), 0);
        let restarted: Vec<Token> = restarted.collect();
        assert_eq!(
            &full[index..],
            &restarted[..],
            "restart at {start} in {text:?}"
        );
    }
}

#[test]
fn test_lexer_restart_in_raw_literal() {
    check_restart(r####"fn main(){ r##a#"text"### }"####);
}

#[test]
fn test_lexer_restart_in_invalid_raw_literal() {
    check_restart("fn main(){ r##a\u{8}#\"text\"### }");
}

fn kinds(text: &str) -> Vec<(SyntaxKind, &str)> {
    tokenize(text, RsLexer::default()).collect()
}

fn single(text: &str) -> SyntaxKind {
    let tokens = kinds(text);
    assert_eq!(tokens.len(), 1, "{text:?} lexed as {tokens:?}");
    tokens[0].0
}

#[test]
fn test_tokens_cover_text() {
    let text =
        "fn main() { let x = 'a'; /* nested /* */ */ r#\"raw\"# 0x1F_u8 'static }\n//! doc\n";
    let tokens = lex(text);
    let total: u32 = tokens.iter().map(|(_, len)| len.raw()).sum();
    assert_eq!(total as usize, text.len());
}

#[test]
fn test_shebang_only_at_start() {
    assert_eq!(
        kinds("#!/usr/bin/env run-cargo-script\nfn"),
        vec![
            (SHEBANG_LINE, "#!/usr/bin/env run-cargo-script"),
            (WHITE_SPACE, "\n"),
            (FN, "fn"),
        ]
    );
    assert_eq!(
        kinds("#![attr]"),
        vec![
            (SHA, "#"),
            (EXCL, "!"),
            (LBRACK, "["),
            (IDENTIFIER, "attr"),
            (RBRACK, "]")
        ]
    );
    assert_eq!(
        kinds(" #!x"),
        vec![
            (WHITE_SPACE, " "),
            (SHA, "#"),
            (EXCL, "!"),
            (IDENTIFIER, "x")
        ]
    );
    assert_eq!(kinds("#!"), vec![(SHA, "#"), (EXCL, "!")]);
    assert_eq!(
        kinds("#!\r\n"),
        vec![(SHEBANG_LINE, "#!"), (WHITE_SPACE, "\r\n")]
    );
}

#[test]
fn test_lifetimes_and_chars() {
    assert_eq!(single("'a"), QUOTE_IDENTIFIER);
    assert_eq!(single("'static"), QUOTE_IDENTIFIER);
    assert_eq!(single("'r#async"), QUOTE_IDENTIFIER);
    assert_eq!(single("'a'"), CHAR_LITERAL);
    assert_eq!(single("'\\n'"), CHAR_LITERAL);
    assert_eq!(single("'\\''"), CHAR_LITERAL);
    assert_eq!(single("'\\u{1F600}'"), CHAR_LITERAL);
    assert_eq!(single("'\\x7f'"), CHAR_LITERAL);
    assert_eq!(single("'ab'"), CHAR_LITERAL);
    assert_eq!(single("'a'suffix"), CHAR_LITERAL);
    assert_eq!(single("'ы'"), CHAR_LITERAL);
    assert_eq!(single("'"), CHAR_LITERAL);
    assert_eq!(
        kinds("'a: loop"),
        vec![
            (QUOTE_IDENTIFIER, "'a"),
            (COLON, ":"),
            (WHITE_SPACE, " "),
            (LOOP, "loop")
        ]
    );
    assert_eq!(kinds("'1'"), vec![(CHAR_LITERAL, "'1'")]);
    assert_eq!(
        kinds("'\n'"),
        vec![
            (CHAR_LITERAL, "'"),
            (WHITE_SPACE, "\n"),
            (CHAR_LITERAL, "'")
        ]
    );
    assert_eq!(single("b'x'"), BYTE_LITERAL);
    assert_eq!(single("b'\\xff'"), BYTE_LITERAL);
    assert_eq!(single("b'"), BYTE_LITERAL);
}

#[test]
fn test_string_literal_kinds() {
    assert_eq!(single("\"hello\""), STRING_LITERAL);
    assert_eq!(single("\"multi\nline\""), STRING_LITERAL);
    assert_eq!(single("\"esc\\\"aped\""), STRING_LITERAL);
    assert_eq!(single("\"unterminated"), STRING_LITERAL);
    assert_eq!(single("\"trailing backslash\\"), STRING_LITERAL);
    assert_eq!(single("\"suffix\"abc"), STRING_LITERAL);
    assert_eq!(single("b\"bytes\""), BYTE_STRING_LITERAL);
    assert_eq!(single("c\"cstr\""), CSTRING_LITERAL);
    assert_eq!(single("r\"raw\""), RAW_STRING_LITERAL);
    assert_eq!(single("r#\"raw \" quote\"#"), RAW_STRING_LITERAL);
    assert_eq!(single("r###\"a\"## b\"###"), RAW_STRING_LITERAL);
    assert_eq!(single("br#\"raw bytes\"#"), RAW_BYTE_STRING_LITERAL);
    assert_eq!(single("cr\"raw c\""), RAW_CSTRING_LITERAL);
    assert_eq!(single("r#\"unterminated"), RAW_STRING_LITERAL);
    assert_eq!(single("r\"x\"suffix"), RAW_STRING_LITERAL);
    assert_eq!(
        kinds("r#\"a\"##"),
        vec![(RAW_STRING_LITERAL, "r#\"a\"#"), (SHA, "#")]
    );
    assert_eq!(
        kinds("r##a"),
        vec![(BAD_CHARACTER, "r##"), (IDENTIFIER, "a")]
    );
    assert_eq!(kinds("br#"), vec![(BAD_CHARACTER, "br#")]);
}

#[test]
fn test_identifiers_and_keywords() {
    assert_eq!(single("foo"), IDENTIFIER);
    assert_eq!(single("_foo"), IDENTIFIER);
    assert_eq!(single("_"), UNDERSCORE);
    assert_eq!(single("r#fn"), IDENTIFIER);
    assert_eq!(single("r#_"), IDENTIFIER);
    assert_eq!(single("привет"), IDENTIFIER);
    assert_eq!(single("true"), BOOL_LITERAL);
    assert_eq!(single("false"), BOOL_LITERAL);
    assert_eq!(single("truely"), IDENTIFIER);
    assert_eq!(single("Self"), CSELF);
    assert_eq!(single("self"), SELF);
    assert_eq!(single("macro"), MACRO_KW);
    assert_eq!(single("type"), TYPE_KW);
    assert_eq!(single("union"), IDENTIFIER);
    assert_eq!(single("dyn"), IDENTIFIER);
    assert_eq!(single("async"), IDENTIFIER);
    assert_eq!(single("macro_rules"), IDENTIFIER);
    assert_eq!(kinds("r#"), vec![(BAD_CHARACTER, "r#")]);
    assert_eq!(kinds("r"), vec![(IDENTIFIER, "r")]);
}

#[test]
fn test_number_kinds() {
    for text in [
        "0", "123", "1_000", "0x1F", "0xff_u8", "0o777", "0b1010", "1e10", "1E-3", "2e+5f64",
        "1u32", "0b12", "0x", "0b1_2", "0x1e+5", "1e", "1_f32", "1r#abc",
    ] {
        assert_eq!(single(text), INTEGER_LITERAL, "{text}");
    }
    assert_eq!(
        kinds("1.5"),
        vec![(INTEGER_LITERAL, "1"), (DOT, "."), (INTEGER_LITERAL, "5")]
    );
    assert_eq!(
        kinds("1..2"),
        vec![
            (INTEGER_LITERAL, "1"),
            (DOTDOT, ".."),
            (INTEGER_LITERAL, "2")
        ]
    );
    assert_eq!(kinds("1e+"), vec![(INTEGER_LITERAL, "1e"), (PLUS, "+")]);
    assert_eq!(single("0b2"), INTEGER_LITERAL);
    assert_eq!(
        kinds("1b'x'"),
        vec![(INTEGER_LITERAL, "1b"), (CHAR_LITERAL, "'x'")]
    );
    assert_eq!(kinds("1r#"), vec![(INTEGER_LITERAL, "1r"), (SHA, "#")]);
}

#[test]
fn test_comment_kinds() {
    assert_eq!(single("// comment"), EOL_COMMENT);
    assert_eq!(single("//// not doc"), EOL_COMMENT);
    assert_eq!(single("/// outer"), OUTER_EOL_DOC_COMMENT);
    assert_eq!(single("///"), OUTER_EOL_DOC_COMMENT);
    assert_eq!(single("//! inner"), INNER_EOL_DOC_COMMENT);
    assert_eq!(single("/* block */"), BLOCK_COMMENT);
    assert_eq!(single("/* a /* nested */ b */"), BLOCK_COMMENT);
    assert_eq!(single("/* unterminated /* nested */"), BLOCK_COMMENT);
    assert_eq!(single("/** outer */"), OUTER_BLOCK_DOC_COMMENT);
    assert_eq!(single("/*! inner */"), INNER_BLOCK_DOC_COMMENT);
    assert_eq!(single("/**/"), BLOCK_COMMENT);
    assert_eq!(single("/***/"), BLOCK_COMMENT);
    assert_eq!(single("/*** not doc */"), BLOCK_COMMENT);
    assert_eq!(single("/**"), OUTER_BLOCK_DOC_COMMENT);
    assert_eq!(single("/// a\n/// b\n    /// c"), OUTER_EOL_DOC_COMMENT);
    assert_eq!(single("//! a\r\n//! b\n\t//! c"), INNER_EOL_DOC_COMMENT);
    assert_eq!(
        kinds("/// a\n//// b"),
        vec![
            (OUTER_EOL_DOC_COMMENT, "/// a"),
            (WHITE_SPACE, "\n"),
            (EOL_COMMENT, "//// b"),
        ]
    );
    assert_eq!(
        kinds("/// a\n\n/// b"),
        vec![
            (OUTER_EOL_DOC_COMMENT, "/// a"),
            (WHITE_SPACE, "\n\n"),
            (OUTER_EOL_DOC_COMMENT, "/// b"),
        ]
    );
    assert_eq!(
        kinds("/// a\n//! b"),
        vec![
            (OUTER_EOL_DOC_COMMENT, "/// a"),
            (WHITE_SPACE, "\n"),
            (INNER_EOL_DOC_COMMENT, "//! b"),
        ]
    );
    assert_eq!(
        kinds("x;  /// doc"),
        vec![
            (IDENTIFIER, "x"),
            (SEMICOLON, ";"),
            (OUTER_EOL_DOC_COMMENT, "  /// doc")
        ]
    );
    assert_eq!(
        kinds("  ////x"),
        vec![
            (OUTER_EOL_DOC_COMMENT, "  ///"),
            (DIV, "/"),
            (IDENTIFIER, "x")
        ]
    );
    assert_eq!(
        kinds("  // x"),
        vec![(WHITE_SPACE, "  "), (EOL_COMMENT, "// x")]
    );
}

#[test]
fn test_punctuation() {
    let text = "{ } [ ] ( ) :: : ; , . .. ... ..= = != == ! += + -= - # |= &= & | < ^= ^ *= * /= / %= % > -> => ? ~ @ _ $";
    let expected = [
        LBRACE, RBRACE, LBRACK, RBRACK, LPAREN, RPAREN, COLONCOLON, COLON, SEMICOLON, COMMA, DOT,
        DOTDOT, DOTDOTDOT, DOTDOTEQ, EQ, EXCLEQ, EQEQ, EXCL, PLUSEQ, PLUS, MINUSEQ, MINUS, SHA,
        OREQ, ANDEQ, AND, OR, LT, XOREQ, XOR, MULEQ, MUL, DIVEQ, DIV, REMEQ, REM, GT, ARROW,
        FAT_ARROW, Q, T, AT, UNDERSCORE, DOLLAR,
    ];
    let actual: Vec<SyntaxKind> = kinds(text)
        .into_iter()
        .map(|(kind, _)| kind)
        .filter(|&kind| kind != WHITE_SPACE)
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(
        kinds("&&||<<>>"),
        vec![
            (AND, "&"),
            (AND, "&"),
            (OR, "|"),
            (OR, "|"),
            (LT, "<"),
            (LT, "<"),
            (GT, ">"),
            (GT, ">"),
        ]
    );
    assert_eq!(
        kinds("\u{c}€"),
        vec![(BAD_CHARACTER, "\u{c}"), (BAD_CHARACTER, "€")]
    );
}

#[test]
fn test_get_rust_lexer_token_type() {
    assert_eq!(get_rust_lexer_token_type("foo"), Some(IDENTIFIER));
    assert_eq!(get_rust_lexer_token_type("fn"), Some(FN));
    assert_eq!(get_rust_lexer_token_type("foo bar"), None);
    assert_eq!(get_rust_lexer_token_type(""), None);
}

#[test]
fn test_highlighting_lexer_splits_escapes() {
    let tokens: Vec<_> = tokenize("x = \"a\\nb\\q\";", RsHighlightingLexer::default()).collect();
    assert_eq!(
        tokens,
        vec![
            (TokenType::Rust(IDENTIFIER), "x"),
            (TokenType::Rust(WHITE_SPACE), " "),
            (TokenType::Rust(EQ), "="),
            (TokenType::Rust(WHITE_SPACE), " "),
            (TokenType::Rust(STRING_LITERAL), "\"a"),
            (TokenType::ValidStringEscape, "\\n"),
            (TokenType::Rust(STRING_LITERAL), "b"),
            (TokenType::InvalidCharacterEscape, "\\q"),
            (TokenType::Rust(STRING_LITERAL), "\""),
            (TokenType::Rust(SEMICOLON), ";"),
        ]
    );
}

#[test]
fn test_lexer_fuzzy() {
    let alphabet: Vec<char> = "abr#\"'/*!\\ \n\r\t0x1e_.=<>-{}[]é😀bc".chars().collect();
    let mut seed = 0xdead_beef_cafe_f00du64;
    let mut next = |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    for _ in 0..5000 {
        let length = next(30);
        let text: String = (0..length)
            .map(|_| alphabet[next(alphabet.len())])
            .collect();
        let mut end = 0;
        for token in RsLexer::new(&text) {
            assert_eq!(token.range.start().raw() as usize, end, "{text:?}");
            assert!(!token.range.is_empty(), "{text:?}");
            end = token.range.end().raw() as usize;
        }
        assert_eq!(end, text.len(), "{text:?}");
        let highlighted: usize = tokenize(&text, RsHighlightingLexer::default())
            .map(|(_, t)| t.len())
            .sum();
        assert_eq!(highlighted, text.len(), "{text:?}");
        check_restart(&text);
    }
}
