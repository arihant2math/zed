//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsFnMainCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::red::SyntaxToken;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes `fn main() {}` in an incomplete function declaration at the root of a crate that
/// can have a `main` function but doesn't have one yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFnMainCompletionProvider;

impl CompletionProvider for RsFnMainCompletionProvider {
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

impl RsCompletionProvider for RsFnMainCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}

impl RsFnMainCompletionProvider {
    /// Whether `element` is in the root module of a crate that can have a `main` function and
    /// doesn't have one.
    fn should_add_completion(db: &RoverDb, element: &SyntaxToken) -> bool {
        todo!()
    }
}
