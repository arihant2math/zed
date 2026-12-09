//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsStringLiteralSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_ALL_STRING_LITERALS;

use crate::word_selection::ExtendWordSelectionHandler;

pub struct RsStringLiteralSelectionHandler;

impl ExtendWordSelectionHandler for RsStringLiteralSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        RS_ALL_STRING_LITERALS.contains(e.kind())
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
