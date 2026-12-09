//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsFullMacroArgumentCompletionProvider.kt

use rover_base::openapiext::Testmark;
use rover_core::lang_core::DbPsiPattern;
use rover_core::macros::RsExpandedElementSyntaxTokenExt;
use rover_core::psi::attr_cache::AttrCache;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroArgument;
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::rs_completion_contributor::rerun_completion;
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
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let position = &parameters.position;
        let Some(dst_element) = position
            .find_expansion_elements(db, &AttrCache::NoCache)
            .and_then(|elements| elements.into_iter().next())
        else {
            return;
        };
        let Some(offset_in_position) = parameters.offset.checked_sub(position.text_range().start())
        else {
            return;
        };
        let dst_offset = dst_element.text_range().start() + offset_in_position;
        RsFullMacroArgumentCompletionProviderTestmarks::TOUCHED.hit();
        let parameters = CompletionParameters {
            position: dst_element,
            offset: dst_offset,
            ..parameters.clone()
        };
        rerun_completion(db, &parameters, result);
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
