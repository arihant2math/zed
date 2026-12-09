//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCompletionConfidence.kt

use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsPatBindingExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsPatBinding;
use rover_syntax::red::SyntaxToken;

/// Decides whether the completion popup is shown automatically while typing, IntelliJ's
/// `CompletionConfidence`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCompletionConfidence;

impl RsCompletionConfidence {
    /// `Some(true)` if the popup must not be shown automatically when typing at `offset` inside
    /// `context_element`, `None` if undecided (IntelliJ's `ThreeState.UNSURE`).
    ///
    /// The popup is skipped when typing a lowercase `let` binding identifier: an uppercase one
    /// probably starts a destructuring pattern like `let Foo { .. }`.
    pub fn should_skip_autopopup(
        &self,
        db: &RoverDb,
        context_element: &SyntaxToken,
        offset: TextSize,
    ) -> Option<bool> {
        if context_element.kind() != SyntaxKind::IDENTIFIER.raw() {
            return None;
        }
        let binding = context_element.parent().and_then(RsPatBinding::cast)?;
        let top_level_pattern = PsiNode::new(binding).top_level_pattern(db);
        let is_let_binding = top_level_pattern
            .parent(db)
            .is_some_and(|parent| parent.kind() == SyntaxKind::LET_DECL);
        if !is_let_binding {
            return None;
        }
        let text = context_element.text();
        let offset_in_element = usize::from(
            offset
                .checked_sub(context_element.text_range().start())
                .unwrap_or_default(),
        );
        let text_before_caret = text
            .get(..offset_in_element.min(text.len()))
            .unwrap_or(&text);
        let starts_lowercase = text.chars().next().is_some_and(char::is_lowercase);
        (starts_lowercase && !"mu".starts_with(text_before_caret)).then_some(true)
    }
}
