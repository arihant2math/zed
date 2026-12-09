//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/lint/RsRustcLintCompletionProvider.kt

use rover_core::lang_core::rs_psi_pattern::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use super::lint::Lint;
use super::rs_lint_completion_provider::{RsLintCompletionProvider, lint_element_pattern};
use super::rustc_lints::RUSTC_LINTS;
use crate::completion::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

pub struct RsRustcLintCompletionProvider;

impl RsLintCompletionProvider for RsRustcLintCompletionProvider {
    fn lints(&self) -> &'static [Lint] {
        RUSTC_LINTS
    }
}

impl CompletionProvider for RsRustcLintCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        self.add_completions(db, parameters, context, result);
    }
}

impl RsCompletionProvider for RsRustcLintCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        lint_element_pattern().into()
    }
}
