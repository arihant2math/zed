//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsBoolCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes `true` and `false` where a `bool` is expected.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsBoolCompletionProvider;

impl CompletionProvider for RsBoolCompletionProvider {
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

impl RsCompletionProvider for RsBoolCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        RsPsiPattern::simple_path_pattern().into()
    }
}
