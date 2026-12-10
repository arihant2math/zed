//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/processors/RsStatementSemicolonFormatProcessor.kt

use rover_base::text::TextRange;
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::processors::util::should_run_punctuation_processor;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::util::{has_rustfmt_skip_attr, is_rustfmt_skipped};

/// Adds the missing semicolons after `return`, `break` and `continue` expressions.
pub struct RsStatementSemicolonFormatProcessor;

impl RsStatementSemicolonFormatProcessor {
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

        let mut elements = Vec::new();
        self.collect(node, range, &mut elements);

        let mut editor = SyntaxEditor::new(node.clone());
        let added = elements
            .iter()
            .filter(|element| self.try_add_semicolon_after(element, &mut editor))
            .count();
        (range.grown(added as i64), editor.finish_text_edit())
    }

    fn collect(&self, node: &SyntaxNode, range: TextRange, elements: &mut Vec<SyntaxNode>) {
        if has_rustfmt_skip_attr(node) {
            return;
        }
        if range.contains_range(node.text_range()) {
            for child in node.children() {
                self.collect(&child, range, elements);
            }
        }

        // Only statements get a semicolon: not match arms, closure bodies or macro arguments
        let is_stmt = node
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::EXPR_STMT.raw());
        let kind = node.kind();
        if is_stmt
            && [
                SyntaxKind::RET_EXPR,
                SyntaxKind::BREAK_EXPR,
                SyntaxKind::CONT_EXPR,
            ]
            .iter()
            .any(|it| it.raw() == kind)
        {
            elements.push(node.clone());
        }
    }

    fn try_add_semicolon_after(&self, element: &SyntaxNode, editor: &mut SyntaxEditor) -> bool {
        let next_sibling = SyntaxElement::from(element.clone()).get_next_non_comment_sibling();
        if next_sibling.is_some_and(|it| it.kind() == SyntaxKind::SEMICOLON.raw()) {
            return false;
        }
        editor.insert_after(element.clone(), RsPsiFactory::new().create_semicolon());
        true
    }
}
