//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsBlockSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{LBRACE, RBRACE, WHITE_SPACE};
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockFields, RsEnumBody, RsMatchBody, RsMembers, RsStructLiteralBody,
};
use rover_syntax::red::{Direction, SyntaxElement};

use crate::word_selection::{ExtendWordSelectionHandler, expand_to_whole_line};

pub struct RsBlockSelectionHandler;

impl ExtendWordSelectionHandler for RsBlockSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        let kind = e.kind();
        RsBlock::can_cast(kind)
            || RsBlockFields::can_cast(kind)
            || RsStructLiteralBody::can_cast(kind)
            || RsEnumBody::can_cast(kind)
            || RsMembers::can_cast(kind)
            || RsMatchBody::can_cast(kind)
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = (db, cursor_offset);
        let start_node = e
            .as_node()?
            .children_with_tokens()
            .find(|child| child.kind() == LBRACE.raw())?
            .siblings_with_tokens(Direction::Next)
            .skip(1)
            .find(|sibling| sibling.kind() != WHITE_SPACE.raw())?;

        let end_node = start_node
            .siblings_with_tokens(Direction::Next)
            .skip(1)
            .find(|sibling| sibling.kind() == RBRACE.raw())?
            .siblings_with_tokens(Direction::Prev)
            .skip(1)
            .find(|sibling| sibling.kind() != WHITE_SPACE.raw())?;

        let start_offset = start_node.text_range().start();
        let end_offset = end_node.text_range().end();
        if start_offset >= end_offset {
            return None;
        }

        Some(expand_to_whole_line(
            editor_text,
            Some(TextRange::new(start_offset, end_offset)),
        ))
    }
}
