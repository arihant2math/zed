//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsQuoteHandler.kt

use rover_base::text::TextSize;
use rover_syntax::generated::SyntaxKind::{
    BYTE_LITERAL, BYTE_STRING_LITERAL, CSTRING_LITERAL, RAW_BYTE_STRING_LITERAL,
    RAW_CSTRING_LITERAL, RAW_STRING_LITERAL, STRING_LITERAL,
};
use rover_syntax::text_edit::TextEditError;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::token_set_of;

use crate::framework::editor::Editor;
use crate::typing::utils::HighlighterIterator;

/// The literals whose quotes are paired. Char literals are not among them because of lifetimes,
/// which use a single `'`: `'a`.
const LITERAL_TOKEN_SET: TokenSet = token_set_of(&[
    BYTE_LITERAL,
    STRING_LITERAL,
    BYTE_STRING_LITERAL,
    CSTRING_LITERAL,
    RAW_STRING_LITERAL,
    RAW_BYTE_STRING_LITERAL,
    RAW_CSTRING_LITERAL,
]);

/// Pairs the quotes of string literals, IntelliJ's `SimpleTokenSetQuoteHandler` over the
/// literal token types of Rust that is also a `MultiCharQuoteHandler` closing raw literals with
/// their hashes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsQuoteHandler;

impl RsQuoteHandler {
    pub fn is_opening_quote(&self, iterator: &HighlighterIterator<'_>, offset: TextSize) -> bool {
        todo!()
    }

    pub fn is_closing_quote(&self, iterator: &HighlighterIterator<'_>, offset: TextSize) -> bool {
        todo!()
    }

    pub fn is_inside_literal(&self, iterator: &HighlighterIterator<'_>) -> bool {
        todo!()
    }

    /// Whether a literal on the line of `offset`, starting at the token of `iterator`, is not
    /// closed. The iterator is restored to its position on return.
    pub fn has_non_closed_literal(
        &self,
        editor: &Editor,
        iterator: &mut HighlighterIterator<'_>,
        offset: TextSize,
    ) -> bool {
        todo!()
    }

    /// Whether the literal at `iterator` is not closed. Since Rust allows multiline literals, an
    /// unclosed quote matches the opening quote of the next literal, so it is the last token of
    /// the document that is checked; the iterator may be moved.
    pub fn is_non_closed_literal(
        &self,
        iterator: &mut HighlighterIterator<'_>,
        chars: &str,
    ) -> bool {
        todo!()
    }

    /// Whether `offset` is deep inside a string literal, i.e. inside its contents rather than its
    /// prefix, delimiters or suffix.
    pub fn is_deep_inside_literal(
        &self,
        iterator: &mut HighlighterIterator<'_>,
        offset: TextSize,
    ) -> bool {
        todo!()
    }

    /// The text closing the raw literal at `iterator`: a quote followed by its hashes.
    pub fn get_closing_quote(
        &self,
        iterator: &HighlighterIterator<'_>,
        offset: TextSize,
    ) -> Option<String> {
        todo!()
    }

    /// Inserts `closing_quote` at `offset` of the document of `editor`.
    pub fn insert_closing_quote(
        &self,
        editor: &mut Editor,
        offset: TextSize,
        closing_quote: &str,
    ) -> Result<(), TextEditError> {
        editor.insert_string(offset, closing_quote)
    }
}

fn advance_to_the_last_token(iterator: &mut HighlighterIterator<'_>) {
    while !iterator.at_end() {
        iterator.advance();
    }
    iterator.retreat();
}
