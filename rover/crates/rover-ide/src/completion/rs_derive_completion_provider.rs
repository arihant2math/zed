//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsDeriveCompletionProvider.kt

use rover_base::stdext::MultiMap;
use rover_core::import::ImportCandidate;
use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes the derivable traits in `#[derive(...)]`: the standard ones (together with the
/// groups of traits they depend on) and the derive proc macros, in scope or importable.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDeriveCompletionProvider;

impl CompletionProvider for RsDeriveCompletionProvider {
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

impl RsCompletionProvider for RsDeriveCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}

impl RsDeriveCompletionProvider {
    /// The derives of the standard library don't have corresponding proc macros, so they are
    /// hardcoded. Unavailable and already derived traits are skipped.
    fn add_completions_for_stdlib_builtin_derives(
        db: &RoverDb,
        position: &SyntaxToken,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }

    fn add_completions_for_in_scope_derives(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        processed_elements: &mut MultiMap<SmolStr, AnyRsElement>,
    ) {
        todo!()
    }

    fn add_completions_for_out_of_scope_derives(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        processed_elements: &MultiMap<SmolStr, AnyRsElement>,
    ) {
        todo!()
    }

    fn create_lookup_element(name: &str, candidate: Option<&ImportCandidate>) -> LookupElement {
        todo!()
    }
}
