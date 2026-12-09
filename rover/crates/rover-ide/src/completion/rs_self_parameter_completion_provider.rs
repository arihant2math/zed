//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsSelfParameterCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes `self` as the first parameter of methods in impls.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSelfParameterCompletionProvider;

impl CompletionProvider for RsSelfParameterCompletionProvider {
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

impl RsCompletionProvider for RsSelfParameterCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}
