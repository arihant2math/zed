//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsStringLiteralManipulator.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsLitExpr};
use rover_syntax::literal::{RsLitExprExt as _, RsLiteralKindKind};
use rover_syntax::text_edit::TextEdit;

use crate::injected::ElementManipulator;
use crate::psi::element::PsiNode;
use crate::psi::rs_psi_factory::RsPsiFactory;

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
        if range != self.get_range_in_element(db, element) {
            return None;
        }

        let old_text = element.text(db);
        let new_text = format!(
            "{}{new_content}{}",
            &old_text[..usize::from(range.start())],
            &old_text[usize::from(range.end())..]
        );

        match RsPsiFactory::new().try_create_expression(&new_text)? {
            RsExpr::LitExpr(_) => {}
            _ => return None,
        }
        Some(TextEdit::replace(element.text_range(), new_text))
    }

    /// Used in "Inject language or reference" intention action to find a text range for injection.
    fn get_range_in_element(&self, db: &RoverDb, element: &PsiNode<RsLitExpr>) -> TextRange {
        let value_range = element
            .syntax_node(db)
            .kind()
            .and_then(|kind| match kind.kind {
                RsLiteralKindKind::String { .. } => kind.offsets()?.value,
                _ => None,
            });
        value_range.unwrap_or_else(|| TextRange::up_to(TextSize::of(&element.text(db))))
    }
}
