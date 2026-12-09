//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/processors/RsMatchArmCommaFormatProcessor.kt

use rover_base::text::TextRange;
use rover_syntax::generated::nodes::RsMatchArm;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::settings::RsCodeStyleSettings;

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
        todo!()
    }

    fn remove_comma_after_block(&self, element: &RsMatchArm, editor: &mut SyntaxEditor) -> bool {
        todo!()
    }
}
