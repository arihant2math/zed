//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsMacroCallSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroArgument;
use rover_syntax::red::SyntaxElement;

use crate::word_selection::ExtendWordSelectionHandler;

/// Extends the selection inside a macro call body by the selection ranges of the elements the
/// body is expanded to.
pub struct RsMacroCallSelectionHandler;

impl ExtendWordSelectionHandler for RsMacroCallSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        e.parent().is_some_and(|parent| {
            parent
                .ancestors()
                .any(|ancestor| RsMacroArgument::can_cast(ancestor.kind()))
        })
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
