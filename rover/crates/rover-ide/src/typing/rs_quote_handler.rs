//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsQuoteHandler.kt

use rover_base::text::TextSize;
use rover_syntax::generated::SyntaxKind::{
    BYTE_LITERAL, BYTE_STRING_LITERAL, CSTRING_LITERAL, RAW_BYTE_STRING_LITERAL,
    RAW_CSTRING_LITERAL, RAW_STRING_LITERAL, STRING_LITERAL,
};
use rover_syntax::lexer::TokenType;
use rover_syntax::text_edit::TextEditError;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_RAW_LITERALS, token_set_of};

use crate::framework::editor::Editor;
use crate::typing::utils::{
    HighlighterIterator, STRING_LITERAL_ESCAPES, get_literal_dumb, get_sibling_tokens,
};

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
        let start = iterator.start();
        let distance = i64::from(u32::from(offset)) - i64::from(u32::from(start));
        match iterator.syntax_kind() {
            Some(RAW_BYTE_STRING_LITERAL | RAW_CSTRING_LITERAL) => distance <= 2,
            Some(BYTE_STRING_LITERAL | CSTRING_LITERAL | RAW_STRING_LITERAL) => distance <= 1,
            Some(BYTE_LITERAL) => distance == 1,
            Some(STRING_LITERAL) => distance == 0,
            _ => false,
        }
    }

    pub fn is_closing_quote(&self, iterator: &HighlighterIterator<'_>, offset: TextSize) -> bool {
        if !is_literal(iterator) {
            return false;
        }
        let (start, end) = (iterator.start(), iterator.end());
        end > start && end - TextSize::new(1) == offset
    }

    pub fn is_inside_literal(&self, iterator: &HighlighterIterator<'_>) -> bool {
        iterator
            .token_type()
            .is_some_and(|token_type| STRING_LITERAL_ESCAPES.contains(&token_type))
            || is_literal(iterator)
    }

    /// Whether a literal on the line of `offset`, starting at the token of `iterator`, is not
    /// closed. The iterator is restored to its position on return.
    pub fn has_non_closed_literal(
        &self,
        editor: &Editor,
        iterator: &mut HighlighterIterator<'_>,
        offset: TextSize,
    ) -> bool {
        let start = iterator.start();
        let chars = editor.text();
        let from = usize::from(offset).min(chars.len());
        let line_end = chars[from..]
            .find('\n')
            .map_or(chars.len(), |newline| from + newline);

        let mut result = false;
        while !iterator.at_end() && usize::from(iterator.start()) < line_end {
            if is_literal(iterator) && self.is_non_closed_literal(iterator, chars) {
                result = true;
                break;
            }
            iterator.advance();
        }

        while iterator.at_end() || iterator.start() != start {
            let was_at_end = iterator.at_end();
            iterator.retreat();
            if was_at_end && iterator.at_end() {
                break;
            }
        }
        result
    }

    /// Whether the literal at `iterator` is not closed. Since Rust allows multiline literals, an
    /// unclosed quote matches the opening quote of the next literal, so it is the last token of
    /// the document that is checked; the iterator may be moved.
    pub fn is_non_closed_literal(
        &self,
        iterator: &mut HighlighterIterator<'_>,
        chars: &str,
    ) -> bool {
        let (start, end) = (usize::from(iterator.start()), usize::from(iterator.end()));
        let last_char = end.checked_sub(1).map(|last| chars.as_bytes()[last]);
        let kind = iterator.syntax_kind();
        if kind == Some(BYTE_LITERAL) {
            return end - start == 2;
        }
        if kind.is_some_and(|kind| RS_RAW_LITERALS.contains(kind.raw())) {
            return !matches!(last_char, Some(b'#' | b'"'));
        }
        if start + 1 >= end || !matches!(last_char, Some(b'"' | b'\'')) {
            return true;
        }
        // Rust allows multiline literals, so an unclosed quote will match with an opening
        // quote of the next literal, so we check that the last token in the document is an
        // unclosed string literal.
        advance_to_the_last_token(iterator);

        is_literal(iterator)
            && get_literal_dumb(iterator)
                .and_then(|literal| literal.offsets())
                .is_some_and(|offsets| offsets.close_delim.is_none())
    }

    /// Whether `offset` is deep inside a string literal, i.e. inside its contents rather than its
    /// prefix, delimiters or suffix.
    pub fn is_deep_inside_literal(
        &self,
        iterator: &mut HighlighterIterator<'_>,
        offset: TextSize,
    ) -> bool {
        if !self.is_inside_literal(iterator) {
            return false;
        }

        let start = iterator.start();

        if iterator
            .syntax_kind()
            .is_some_and(|kind| RS_RAW_LITERALS.contains(kind.raw()))
        {
            return get_literal_dumb(iterator)
                .and_then(|literal| literal.offsets())
                .and_then(|offsets| offsets.value)
                .zip(offset.checked_sub(start))
                .is_some_and(|(value, relative)| value.contains_inclusive(relative));
        }

        if iterator
            .token_type()
            .is_some_and(|token_type| STRING_LITERAL_ESCAPES.contains(&token_type))
        {
            return true;
        }

        let (prev, next) = get_sibling_tokens(iterator);
        let is_escape = |token_type: Option<TokenType>| {
            token_type.is_some_and(|token_type| STRING_LITERAL_ESCAPES.contains(&token_type))
        };

        if !is_escape(prev) {
            return !self.is_opening_quote(iterator, offset);
        }
        if !is_escape(next) {
            return offset
                .checked_sub(TextSize::new(1))
                .is_none_or(|offset| !self.is_closing_quote(iterator, offset));
        }

        true
    }

    /// The text closing the raw literal at `iterator`: a quote followed by its hashes.
    pub fn get_closing_quote(
        &self,
        iterator: &HighlighterIterator<'_>,
        _offset: TextSize,
    ) -> Option<String> {
        let literal = get_literal_dumb(iterator)?;
        if !RS_RAW_LITERALS.contains(literal.element_type.raw()) {
            return None;
        }

        let hashes = literal
            .offsets()
            .and_then(|offsets| offsets.open_delim)
            .map_or(0, |open_delim| usize::from(open_delim.len()) - 1);
        Some(format!("\"{}", "#".repeat(hashes)))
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

fn is_literal(iterator: &HighlighterIterator<'_>) -> bool {
    iterator
        .syntax_kind()
        .is_some_and(|kind| LITERAL_TOKEN_SET.contains(kind.raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_quote_of_raw_literal() {
        let text = "r##\"abc";
        let iterator = HighlighterIterator::new(text, TextSize::new(1));
        assert_eq!(
            RsQuoteHandler.get_closing_quote(&iterator, TextSize::new(1)),
            Some("\"##".to_owned())
        );
    }

    #[test]
    fn unclosed_literals() {
        let handler = RsQuoteHandler;
        let text = "\"abc";
        let mut iterator = HighlighterIterator::new(text, TextSize::new(0));
        assert!(handler.is_non_closed_literal(&mut iterator, text));
        let text = "\"abc\"";
        let mut iterator = HighlighterIterator::new(text, TextSize::new(0));
        assert!(!handler.is_non_closed_literal(&mut iterator, text));
        let text = "b'";
        let mut iterator = HighlighterIterator::new(text, TextSize::new(0));
        assert!(handler.is_non_closed_literal(&mut iterator, text));
    }

    #[test]
    fn deep_inside_raw_literal() {
        let text = "r#\"abc\"#";
        let mut iterator = HighlighterIterator::new(text, TextSize::new(0));
        let handler = RsQuoteHandler;
        assert!(!handler.is_deep_inside_literal(&mut iterator, TextSize::new(1)));
        assert!(handler.is_deep_inside_literal(&mut iterator, TextSize::new(4)));
    }
}
