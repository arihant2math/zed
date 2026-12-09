//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsFieldLikeSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsEnumVariant, RsMatchArm, RsNamedFieldDecl, RsStructLiteralField,
};
use rover_syntax::generated::SyntaxKind::{COMMA, WHITE_SPACE};
use rover_syntax::red::{Direction, SyntaxElement};
use rover_syntax::token_type::RS_COMMENTS;

use crate::word_selection::{ExtendWordSelectionHandler, expand_to_whole_line};

pub struct RsFieldLikeSelectionHandler;

impl RsFieldLikeSelectionHandler {
    pub fn is_field_like_decl(e: &SyntaxElement) -> bool {
        let kind = e.kind();
        RsNamedFieldDecl::can_cast(kind)
            || RsStructLiteralField::can_cast(kind)
            || RsEnumVariant::can_cast(kind)
            || RsMatchArm::can_cast(kind)
    }
}

impl ExtendWordSelectionHandler for RsFieldLikeSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        RsFieldLikeSelectionHandler::is_field_like_decl(e)
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = (db, cursor_offset);
        let range = e.text_range();
        let start = range.start();
        let mut end = range.end();

        // expand the end to include the adjacent comma after the field:
        if let Some(comma) = e
            .siblings_with_tokens(Direction::Next)
            .skip(1)
            .find(|sibling| {
                sibling.kind() != WHITE_SPACE.raw() && !RS_COMMENTS.contains(sibling.kind())
            })
            .filter(|sibling| sibling.kind() == COMMA.raw())
        {
            end = comma.text_range().end();
        }

        Some(expand_to_whole_line(
            editor_text,
            Some(TextRange::new(start, end)),
        ))
    }
}
