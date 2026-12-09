//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/lexer/utils.kt

use crate::generated::SyntaxKind;
use crate::lexer::{Lexer, RsLexer};

/// Lexes the whole `text` with `lexer`, yielding every token type with its text.
pub fn tokenize<'a, L: Lexer<'a>>(
    text: &'a str,
    mut lexer: L,
) -> impl Iterator<Item = (L::TokenType, &'a str)> {
    lexer.start_text(text);
    std::iter::from_fn(move || {
        let token = (lexer.token_type()?, lexer.token_text());
        lexer.advance();
        Some(token)
    })
}

/// The type of the single Rust token `text` consists of, or `None` if it is not exactly one
/// token.
pub fn get_rust_lexer_token_type(text: &str) -> Option<SyntaxKind> {
    let lexer = RsLexer::new(text);
    if lexer.token_end() == text.len() {
        lexer.token_type()
    } else {
        None
    }
}
