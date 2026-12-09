//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsAngleBraceHandlers.kt

use rover_base::text::TextSize;
use rover_syntax::generated::SyntaxKind::{
    COLONCOLON, ENUM, FN, GT, IDENTIFIER, IMPL, LBRACE, LT, RBRACE, SEMICOLON, STRUCT, TRAIT,
    TYPE_KW,
};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::token_set_of;

use crate::framework::editor::Editor;
use crate::typing::rs_brace_handlers::{
    BraceHandler, BraceKind, RsBraceBackspaceHandler, RsBraceHandlersExt, RsBraceTypedHandler,
};
use crate::typing::utils::HighlighterIterator;

const GENERIC_NAMED_ENTITY_KEYWORDS: TokenSet = token_set_of(&[FN, STRUCT, ENUM, TRAIT, TYPE_KW]);

const INVALID_INSIDE_TOKENS: TokenSet = token_set_of(&[LBRACE, RBRACE, SEMICOLON]);

pub type RsAngleBraceTypedHandler = RsBraceTypedHandler<AngleBraceHandler>;

pub type RsAngleBraceBackspaceHandler = RsBraceBackspaceHandler<AngleBraceHandler>;

/// Pairs `<` and `>` of generic parameters and arguments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct AngleBraceHandler;

impl AngleBraceHandler {
    fn is_type_like_identifier(
        &self,
        offset: TextSize,
        editor: &Editor,
        iterator: &HighlighterIterator<'_>,
    ) -> bool {
        if iterator.end() != offset {
            return false;
        }
        let mut chars = editor.text()[iterator.range()].chars();
        if !chars.next().is_some_and(char::is_uppercase) {
            return false;
        }
        let mut rest = chars.peekable();
        rest.peek().is_none() || rest.any(char::is_lowercase)
    }
}

impl BraceHandler for AngleBraceHandler {
    fn opening(&self) -> BraceKind {
        BraceKind::new('<', LT)
    }

    fn closing(&self) -> BraceKind {
        BraceKind::new('>', GT)
    }

    fn should_complete(&self, editor: &Editor) -> bool {
        let offset = editor.caret_offset();
        let Some(mut lexer) = offset
            .checked_sub(TextSize::new(1))
            .and_then(|offset| editor.create_lexer(offset))
        else {
            return false;
        };

        match lexer.syntax_kind() {
            // manual function type specification
            Some(COLONCOLON) => true,
            // generic implementation block
            Some(IMPL) => true,
            Some(IDENTIFIER) => {
                // don't complete angle braces inside identifier
                if lexer.end() != offset {
                    return false;
                }
                // it considers that typical case is only one whitespace character
                // between keyword (fn, enum, etc.) and identifier
                if lexer.start() > TextSize::new(1) {
                    lexer.retreat();
                    lexer.retreat();
                    if lexer
                        .syntax_kind()
                        .is_some_and(|kind| GENERIC_NAMED_ENTITY_KEYWORDS.contains(kind.raw()))
                    {
                        return true;
                    }
                    lexer.advance();
                    lexer.advance();
                }
                self.is_type_like_identifier(offset, editor, &lexer)
            }
            _ => false,
        }
    }

    fn calculate_balance(&self, editor: &Editor) -> i32 {
        let offset = editor.caret_offset().saturating_sub(TextSize::new(1));
        let mut iterator = HighlighterIterator::new(editor.text(), offset);
        while iterator.start() > TextSize::ZERO && !is_invalid_inside(&iterator) {
            iterator.retreat();
        }

        if is_invalid_inside(&iterator) {
            iterator.advance();
        }

        let mut balance = 0;
        while !iterator.at_end() && balance >= 0 && !is_invalid_inside(&iterator) {
            match iterator.syntax_kind() {
                Some(LT) => balance += 1,
                Some(GT) => balance -= 1,
                _ => {}
            }
            iterator.advance();
        }
        balance
    }
}

fn is_invalid_inside(iterator: &HighlighterIterator<'_>) -> bool {
    iterator
        .syntax_kind()
        .is_some_and(|kind| INVALID_INSIDE_TOKENS.contains(kind.raw()))
}
