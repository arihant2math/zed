//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/utils.kt

use rover_base::text::{TextRange, TextSize};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::lexer::{Lexer, RsHighlightingLexer, TokenType};
use rover_syntax::literal::{RsLiteralKind, RsLiteralKindKind};
use rover_syntax::text_edit::TextEditError;

use crate::framework::editor::Editor;

/// The escape token types of the highlighting lexer, IntelliJ's
/// `StringEscapesTokenTypes.STRING_LITERAL_ESCAPES`.
pub const STRING_LITERAL_ESCAPES: [TokenType; 3] = [
    TokenType::ValidStringEscape,
    TokenType::InvalidCharacterEscape,
    TokenType::InvalidUnicodeEscape,
];

/// What a typed-char handler tells the editor, IntelliJ's `TypedHandlerDelegate.Result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypedHandlerResult {
    /// Skip the remaining handlers and the default processing.
    Stop,
    /// Run the remaining handlers.
    Continue,
    /// Skip the remaining handlers but run the default processing.
    Default,
}

/// What an Enter handler tells the editor, IntelliJ's `EnterHandlerDelegate.Result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnterHandlerResult {
    /// Skip the remaining handlers and insert the line break.
    Default,
    /// Run the remaining handlers.
    Continue,
    /// Insert the line break and indent the new line even if indentation is otherwise skipped.
    DefaultForceIndent,
    /// Insert the line break without indenting the new line.
    DefaultSkipIndent,
    /// Skip the remaining handlers and the default processing.
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HighlighterToken {
    token_type: TokenType,
    range: TextRange,
}

/// A cursor over the tokens of a document as lexed by [`RsHighlightingLexer`], IntelliJ's
/// `HighlighterIterator` of an editor highlighter. Retreating before the first token or
/// advancing past the last one puts the iterator at its end; moving back in the opposite
/// direction returns to the boundary token.
#[derive(Debug, Clone)]
pub struct HighlighterIterator<'a> {
    text: &'a str,
    tokens: Vec<HighlighterToken>,
    index: isize,
}

impl<'a> HighlighterIterator<'a> {
    /// An iterator over the tokens of `text` positioned at the token containing `offset`, or at
    /// the last token if `offset` is the end of the text.
    pub fn new(text: &'a str, offset: TextSize) -> HighlighterIterator<'a> {
        let mut lexer = RsHighlightingLexer::new(text);
        let mut tokens = Vec::new();
        while let Some(token_type) = lexer.token_type() {
            let range = TextRange::new(
                TextSize::new(lexer.token_start() as u32),
                TextSize::new(lexer.token_end() as u32),
            );
            tokens.push(HighlighterToken { token_type, range });
            lexer.advance();
        }
        let index = match tokens.last() {
            None => 0,
            Some(last) if offset >= last.range.end() => tokens.len() - 1,
            Some(_) => tokens.partition_point(|token| token.range.end() <= offset),
        };
        HighlighterIterator {
            text,
            tokens,
            index: index as isize,
        }
    }

    /// The whole text of the document.
    pub fn text(&self) -> &'a str {
        self.text
    }

    fn current(&self) -> Option<&HighlighterToken> {
        usize::try_from(self.index)
            .ok()
            .and_then(|index| self.tokens.get(index))
    }

    pub fn at_end(&self) -> bool {
        self.current().is_none()
    }

    /// The type of the current token, `None` at the end.
    pub fn token_type(&self) -> Option<TokenType> {
        self.current().map(|token| token.token_type)
    }

    /// The type of the current token if it is a Rust token rather than an escape sequence.
    pub fn syntax_kind(&self) -> Option<SyntaxKind> {
        match self.token_type()? {
            TokenType::Rust(kind) => Some(kind),
            _ => None,
        }
    }

    /// The range of the current token; an empty range at the end of the text at the end.
    pub fn range(&self) -> TextRange {
        self.current().map_or_else(
            || TextRange::empty(TextSize::of(self.text)),
            |token| token.range,
        )
    }

    pub fn start(&self) -> TextSize {
        self.range().start()
    }

    pub fn end(&self) -> TextSize {
        self.range().end()
    }

    pub fn advance(&mut self) {
        if self.index < self.tokens.len() as isize {
            self.index += 1;
        }
    }

    pub fn retreat(&mut self) {
        if self.index >= 0 {
            self.index -= 1;
        }
    }
}

pub fn is_valid_offset(offset: i64, text: &str) -> bool {
    0 <= offset && offset <= text.len() as i64
}

pub fn is_valid_inner_offset(offset: i64, text: &str) -> bool {
    0 <= offset && offset < text.len() as i64
}

/// The types of the tokens before and after the current one, leaving the iterator in place.
pub fn get_sibling_tokens(
    iterator: &mut HighlighterIterator<'_>,
) -> (Option<TokenType>, Option<TokenType>) {
    iterator.retreat();
    let prev = iterator.token_type();
    iterator.advance();

    iterator.advance();
    let next = iterator.token_type();
    iterator.retreat();

    (prev, next)
}

/// The string or char literal at the iterator, classified by its token text alone.
pub fn get_literal_dumb(iterator: &HighlighterIterator<'_>) -> Option<RsLiteralKind> {
    let kind = iterator.syntax_kind()?;
    let literal = RsLiteralKind::from_token(kind, &iterator.text()[iterator.range()])?;
    matches!(
        literal.kind,
        RsLiteralKindKind::String { .. } | RsLiteralKindKind::Char { .. }
    )
    .then_some(literal)
}

pub trait UtilsDocumentExt {
    fn delete_char(&mut self, offset: TextSize) -> Result<(), TextEditError>;
}

impl UtilsDocumentExt for Editor {
    fn delete_char(&mut self, offset: TextSize) -> Result<(), TextEditError> {
        self.delete_string(TextRange::at(offset, TextSize::new(1)))
    }
}

pub trait UtilsCharSequenceExt {
    fn ends_with_unescaped_backslash(&self) -> bool;
}

impl UtilsCharSequenceExt for str {
    fn ends_with_unescaped_backslash(&self) -> bool {
        self.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
    }
}
