//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsBlockSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockFields, RsEnumBody, RsMatchBody, RsMembers, RsStructLiteralBody,
};
use rover_syntax::red::SyntaxElement;

use crate::word_selection::ExtendWordSelectionHandler;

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
        todo!()
    }
}
