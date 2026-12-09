//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;

use crate::framework::completion::CompletionProvider;

/// A completion provider that knows the positions it is applicable to, see
/// [`RsCompletionContributor::extend`](crate::completion::RsCompletionContributor::extend).
pub trait RsCompletionProvider: CompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern;
}
