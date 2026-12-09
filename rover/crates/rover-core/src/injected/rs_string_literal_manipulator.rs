//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsStringLiteralManipulator.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::text_edit::TextEdit;

use crate::injected::ElementManipulator;
use crate::psi::element::PsiNode;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsStringLiteralManipulator;

impl ElementManipulator<RsLitExpr> for RsStringLiteralManipulator {
    fn handle_content_change(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsLitExpr>,
        range: TextRange,
        new_content: &str,
    ) -> Option<TextEdit> {
        todo!()
    }

    /// Used in "Inject language or reference" intention action to find a text range for injection.
    fn get_range_in_element(&self, db: &RoverDb, element: &PsiNode<RsLitExpr>) -> TextRange {
        todo!()
    }
}
