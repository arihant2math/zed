//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsAngleBraceHandlers.kt

use rover_base::text::TextSize;
use rover_syntax::generated::SyntaxKind::{
    ENUM, FN, GT, LBRACE, LT, RBRACE, SEMICOLON, STRUCT, TRAIT, TYPE_KW,
};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::token_set_of;

use crate::framework::editor::Editor;
use crate::typing::rs_brace_handlers::{
    BraceHandler, BraceKind, RsBraceBackspaceHandler, RsBraceTypedHandler,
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
        todo!()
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
        todo!()
    }

    fn calculate_balance(&self, editor: &Editor) -> i32 {
        todo!()
    }
}
