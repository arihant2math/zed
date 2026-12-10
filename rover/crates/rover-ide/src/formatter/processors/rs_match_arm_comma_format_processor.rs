//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/processors/RsMatchArmCommaFormatProcessor.kt

use rover_base::text::TextRange;
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsMatchArm};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::processors::util::should_run_punctuation_processor;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::util::{has_rustfmt_skip_attr, is_rustfmt_skipped};

/// Removes the comma after a match arm whose expression is a block.
pub struct RsMatchArmCommaFormatProcessor;

impl RsMatchArmCommaFormatProcessor {
    /// Returns the edit for the subtree of `node` and the `range` adjusted for it.
    pub fn process(
        &self,
        node: &SyntaxNode,
        range: TextRange,
        settings: &RsCodeStyleSettings,
    ) -> (TextRange, TextEdit) {
        if !should_run_punctuation_processor(settings) {
            return (range, TextEdit::default());
        }

        if node
            .parent()
            .is_some_and(|parent| is_rustfmt_skipped(&parent))
        {
            return (range, TextEdit::default());
        }

        let mut editor = SyntaxEditor::new(node.clone());
        let mut removed_commas = 0;
        self.visit(node, range, &mut editor, &mut removed_commas);
        (range.grown(-removed_commas), editor.finish_text_edit())
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        range: TextRange,
        editor: &mut SyntaxEditor,
        removed_commas: &mut i64,
    ) {
        if has_rustfmt_skip_attr(node) {
            return;
        }
        if range.contains_range(node.text_range()) {
            for child in node.children() {
                self.visit(&child, range, editor, removed_commas);
            }
        }

        if let Some(arm) = RsMatchArm::cast(node.clone())
            && self.remove_comma_after_block(&arm, editor)
        {
            *removed_commas += 1;
        }
    }

    fn remove_comma_after_block(&self, element: &RsMatchArm, editor: &mut SyntaxEditor) -> bool {
        let Some(RsExpr::BlockExpr(expr)) = element.expr() else {
            return false;
        };
        if expr.unsafe_().is_some() {
            return false;
        }
        let Some(comma) = SyntaxElement::from(expr.syntax().clone()).get_next_non_comment_sibling()
        else {
            return false;
        };
        if comma.kind() == SyntaxKind::COMMA.raw() {
            editor.delete(comma);
            return true;
        }
        false
    }
}
