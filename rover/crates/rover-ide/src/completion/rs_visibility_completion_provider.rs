//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsVisibilityCompletionProvider.kt

use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext,
};

/// Completes the visibility modifiers `pub`, `pub(crate)`, `pub(super)` and `pub()`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsVisibilityCompletionProvider;

impl CompletionProvider for RsVisibilityCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

/// Inserts a space after the completed item if it's not already present.
fn insert_space_if_needed(context: &mut InsertionContext<'_>) {
    todo!()
}
