//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsStructPatRestCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPatStruct;
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes `..` in struct patterns.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsStructPatRestCompletionProvider;

impl CompletionProvider for RsStructPatRestCompletionProvider {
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

impl RsCompletionProvider for RsStructPatRestCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .with_super_parent(3, psi_element_of::<RsPatStruct>())
            .into()
    }
}
