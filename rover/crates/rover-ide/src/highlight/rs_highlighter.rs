//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/highlight/RsHighlighter.kt

use rover_base::colors::RsColor;
use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::lexer::{RsHighlightingLexer, TokenType};
use rover_syntax::token_type::{RS_DOC_COMMENTS, RS_KEYWORDS, RS_OPERATORS};

/// Maps the tokens of the highlighting lexer to the colors they are highlighted with.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsHighlighter;

impl RsHighlighter {
    pub fn get_highlighting_lexer<'a>(&self, text: &'a str) -> RsHighlightingLexer<'a> {
        RsHighlightingLexer::new(text)
    }

    pub fn get_token_highlights(&self, token_type: TokenType) -> Vec<RsColor> {
        RsHighlighter::map(token_type).into_iter().collect()
    }

    pub fn map(token_type: TokenType) -> Option<RsColor> {
        let kind = match token_type {
            TokenType::Rust(kind) => kind,
            TokenType::ValidStringEscape => return Some(RsColor::ValidStringEscape),
            TokenType::InvalidCharacterEscape | TokenType::InvalidUnicodeEscape => {
                return Some(RsColor::InvalidStringEscape);
            }
        };
        let color = match kind {
            QUOTE_IDENTIFIER => RsColor::Lifetime,

            CHAR_LITERAL | BYTE_LITERAL => RsColor::Char,
            STRING_LITERAL
            | BYTE_STRING_LITERAL
            | CSTRING_LITERAL
            | RAW_STRING_LITERAL
            | RAW_BYTE_STRING_LITERAL
            | RAW_CSTRING_LITERAL => RsColor::String,
            INTEGER_LITERAL | FLOAT_LITERAL => RsColor::Number,

            BLOCK_COMMENT => RsColor::BlockComment,
            EOL_COMMENT => RsColor::EolComment,

            kind if RS_DOC_COMMENTS.contains(kind.raw()) => RsColor::DocComment,

            LPAREN | RPAREN => RsColor::Parentheses,
            LBRACE | RBRACE => RsColor::Braces,
            LBRACK | RBRACK => RsColor::Brackets,

            SEMICOLON => RsColor::Semicolon,
            DOT => RsColor::Dot,
            COMMA => RsColor::Comma,

            UNSAFE => RsColor::KeywordUnsafe,
            BOOL_LITERAL => RsColor::Keyword,
            kind if RS_KEYWORDS.contains(kind.raw()) => RsColor::Keyword,
            kind if RS_OPERATORS.contains(kind.raw()) => RsColor::Operators,

            _ => return None,
        };
        Some(color)
    }
}
