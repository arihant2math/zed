//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsFieldLikeSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsEnumVariant, RsMatchArm, RsNamedFieldDecl, RsStructLiteralField,
};
use rover_syntax::red::SyntaxElement;

use crate::word_selection::ExtendWordSelectionHandler;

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
        todo!()
    }
}
