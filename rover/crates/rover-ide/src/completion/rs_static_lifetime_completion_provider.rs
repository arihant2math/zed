//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsStaticLifetimeCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes `'static` in lifetimes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsStaticLifetimeCompletionProvider;

impl CompletionProvider for RsStaticLifetimeCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        result.add_element(LookupElement::create("'static").bold());
    }
}

impl RsCompletionProvider for RsStaticLifetimeCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        RsPsiPattern::lifetime_identifier().into()
    }
}
