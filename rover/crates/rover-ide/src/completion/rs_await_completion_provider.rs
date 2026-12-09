//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsAwaitCompletionProvider.kt

use rover_base::user_data::Key;
use rover_core::lang_core::DbPsiPattern;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes the postfix `.await` on futures (since edition 2018).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAwaitCompletionProvider;

/// The output type of the awaited future, saved by the pattern.
static AWAIT_TY: Key<Ty> = Key::new("AWAIT_TY");

impl CompletionProvider for RsAwaitCompletionProvider {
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

impl RsCompletionProvider for RsAwaitCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}
