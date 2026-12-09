//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsFullMacroArgumentCompletionProvider.kt

use rover_base::openapiext::Testmark;
use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroArgument;
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Provides completion inside a macro argument (e.g. `foo!(/*caret*/)`) if the macro IS
/// expanded successfully: completion is rerun at the corresponding position in the expansion.
/// If the macro is not expanded successfully, [`RsPartialMacroArgumentCompletionProvider`] is
/// used.
///
/// [`RsPartialMacroArgumentCompletionProvider`]: crate::completion::RsPartialMacroArgumentCompletionProvider
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFullMacroArgumentCompletionProvider;

impl CompletionProvider for RsFullMacroArgumentCompletionProvider {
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

impl RsCompletionProvider for RsFullMacroArgumentCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .inside(psi_element_of::<RsMacroArgument>())
            .into()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsFullMacroArgumentCompletionProviderTestmarks;

impl RsFullMacroArgumentCompletionProviderTestmarks {
    pub const TOUCHED: Testmark =
        Testmark::new("RsFullMacroArgumentCompletionProviderTestmarks.Touched");
}
