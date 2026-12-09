//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsGroupSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsMembers, RsStmt};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_COMMENTS;

use crate::word_selection::{ExtendWordSelectionHandler, RsFieldLikeSelectionHandler};

pub struct RsGroupSelectionHandler;

impl ExtendWordSelectionHandler for RsGroupSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        RsStmt::can_cast(e.kind())
            || RsFieldLikeSelectionHandler::is_field_like_decl(e)
            || e.parent().is_some_and(|parent| RsMembers::can_cast(parent.kind()))
            || RS_COMMENTS.contains(e.kind())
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
