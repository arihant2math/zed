//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/lint/RsClippyLintCompletionProvider.kt

use rover_core::lang_core::rs_psi_pattern::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use super::clippy_lints::CLIPPY_LINTS;
use super::lint::Lint;
use super::rs_lint_completion_provider::{
    RsLintCompletionProvider, lint_element_pattern, position_path,
};
use crate::completion::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

pub struct RsClippyLintCompletionProvider;

impl RsLintCompletionProvider for RsClippyLintCompletionProvider {
    fn prefix(&self) -> &'static str {
        "clippy::"
    }

    fn lints(&self) -> &'static [Lint] {
        CLIPPY_LINTS
    }
}

impl CompletionProvider for RsClippyLintCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        self.add_completions(db, parameters, context, result);

        let Some(path) = position_path(parameters) else {
            return;
        };
        if self.get_path_prefix(db, &path).is_empty() {
            self.add_lint_to_completion(result, &Lint::new("clippy", true), Some(self.prefix()));
        }
    }
}

impl RsCompletionProvider for RsClippyLintCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        lint_element_pattern().into()
    }
}
