//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsReprCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes the layouts in `#[repr(...)]` of structs, enums and unions.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsReprCompletionProvider;

impl CompletionProvider for RsReprCompletionProvider {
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

impl RsCompletionProvider for RsReprCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}
