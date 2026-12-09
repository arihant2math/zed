//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsVisRestrictionCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Provides completion inside a visibility restriction: `pub(<here>)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsVisRestrictionCompletionProvider;

impl CompletionProvider for RsVisRestrictionCompletionProvider {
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

impl RsCompletionProvider for RsVisRestrictionCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}
