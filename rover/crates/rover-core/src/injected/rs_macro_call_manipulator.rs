//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsMacroCallManipulator.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::text_edit::TextEdit;

use crate::injected::ElementManipulator;
use crate::psi::element::PsiNode;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsMacroCallManipulator;

impl ElementManipulator<RsMacroCall> for RsMacroCallManipulator {
    fn handle_content_change(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsMacroCall>,
        range: TextRange,
        new_content: &str,
    ) -> Option<TextEdit> {
        todo!()
    }

    /// Used in "Inject language or reference" intention action to find a text range for injection.
    fn get_range_in_element(&self, db: &RoverDb, element: &PsiNode<RsMacroCall>) -> TextRange {
        todo!()
    }
}
