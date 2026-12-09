//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsLiteralSuffixCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes the type suffixes of number literals without a suffix: `1i3` -> `1i32`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLiteralSuffixCompletionProvider;

impl CompletionProvider for RsLiteralSuffixCompletionProvider {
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

impl RsCompletionProvider for RsLiteralSuffixCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}

fn get_valid_suffixes(literal: &str) -> Vec<&'static str> {
    todo!()
}

/// In `1i3/*caret*/`, `i32` is the suffix to complete: the common part `i3` is removed from the
/// suffix, otherwise the result would be `1i3i32`.
fn try_to_complete_suffix(suffix: &str, literal: &str, result: &mut CompletionResultSet) {
    todo!()
}

fn all_non_empty_prefixes(text: &str) -> impl Iterator<Item = &str> {
    text.char_indices()
        .map(move |(i, c)| &text[..i + c.len_utf8()])
}
