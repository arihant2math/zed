//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCfgPanicCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertHandler,
    InsertionContext, LookupElement,
};

/// Completes the values of `cfg(panic = "...")`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCfgPanicCompletionProvider;

impl CompletionProvider for RsCfgPanicCompletionProvider {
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

impl RsCompletionProvider for RsCfgPanicCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        RsPsiPattern::inside_any_cfg_flag_value("panic").into()
    }
}

/// Surrounds the inserted item with quotes unless it is inserted into a string literal.
#[derive(Debug, Clone, Copy, Default)]
pub struct RustStringLiteralInsertionHandler;

impl InsertHandler for RustStringLiteralInsertionHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        todo!()
    }
}
