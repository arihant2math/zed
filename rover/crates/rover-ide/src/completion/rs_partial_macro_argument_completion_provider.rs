//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsPartialMacroArgumentCompletionProvider.kt

use rover_base::openapiext::Testmark;
use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroArgument;
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Provides completion inside a macro argument (e.g. `foo!(/*caret*/)`) if the macro is NOT
/// expanded successfully: the argument is parsed as the code fragments the macro could match
/// at the caret, and completion is rerun in them. If the macro is expanded successfully,
/// [`RsFullMacroArgumentCompletionProvider`] is used.
///
/// [`RsFullMacroArgumentCompletionProvider`]: crate::completion::RsFullMacroArgumentCompletionProvider
#[derive(Debug, Clone, Copy, Default)]
pub struct RsPartialMacroArgumentCompletionProvider;

impl CompletionProvider for RsPartialMacroArgumentCompletionProvider {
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

impl RsCompletionProvider for RsPartialMacroArgumentCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .inside(psi_element_of::<RsMacroArgument>())
            .into()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsPartialMacroArgumentCompletionProviderTestmarks;

impl RsPartialMacroArgumentCompletionProviderTestmarks {
    pub const TOUCHED: Testmark =
        Testmark::new("RsPartialMacroArgumentCompletionProviderTestmarks.Touched");
}
