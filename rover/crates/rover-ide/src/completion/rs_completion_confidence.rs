//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCompletionConfidence.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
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
        todo!()
    }
}
