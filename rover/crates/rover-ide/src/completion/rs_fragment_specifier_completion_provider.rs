//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsFragmentSpecifierCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroBinding;
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes the fragment specifiers of `macro_rules!` bindings: `$x:expr`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFragmentSpecifierCompletionProvider;

impl CompletionProvider for RsFragmentSpecifierCompletionProvider {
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

impl RsCompletionProvider for RsFragmentSpecifierCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .with_parent(psi_element_of::<RsMacroBinding>())
            .into()
    }
}
