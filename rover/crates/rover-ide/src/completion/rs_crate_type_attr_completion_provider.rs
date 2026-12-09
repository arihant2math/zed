//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCrateTypeAttrCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::pattern::{ProcessingContext, psi_element_of_kind};

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes the known crate types in `#![crate_type = "..."]`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCrateTypeAttrCompletionProvider;

impl CompletionProvider for RsCrateTypeAttrCompletionProvider {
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

impl RsCompletionProvider for RsCrateTypeAttrCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element_of_kind(SyntaxKind::STRING_LITERAL.raw())
            .with_parent(RsPsiPattern::inside_crate_type_attr_value())
            .into()
    }
}
