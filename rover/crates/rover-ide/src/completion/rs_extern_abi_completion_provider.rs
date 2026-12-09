//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsExternAbiCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes the calling conventions in `extern "..."`, adding the feature attribute a
/// convention requires on insertion.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExternAbiCompletionProvider;

impl CompletionProvider for RsExternAbiCompletionProvider {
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

impl RsCompletionProvider for RsExternAbiCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}
