//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/processors/RsStatementSemicolonFormatProcessor.kt

use rover_base::text::TextRange;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::settings::RsCodeStyleSettings;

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
        todo!()
    }

    fn try_add_semicolon_after(&self, element: &SyntaxNode, editor: &mut SyntaxEditor) -> bool {
        todo!()
    }
}
