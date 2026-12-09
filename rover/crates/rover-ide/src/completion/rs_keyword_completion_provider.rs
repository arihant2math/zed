//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsKeywordCompletionProvider.kt

use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;
use smol_str::SmolStr;

use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the given keywords, followed by a space or a `;` where needed.
#[derive(Debug, Clone)]
pub struct RsKeywordCompletionProvider {
    keywords: Vec<SmolStr>,
}

impl RsKeywordCompletionProvider {
    pub fn new(keywords: &[&str]) -> RsKeywordCompletionProvider {
        RsKeywordCompletionProvider {
            keywords: keywords.iter().copied().map(SmolStr::new).collect(),
        }
    }
}

impl CompletionProvider for RsKeywordCompletionProvider {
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

pub trait RsKeywordCompletionProviderExt {
    /// Inserts `suffix` after the completed item and moves the caret after it.
    fn add_suffix(&mut self, suffix: &str);
}

impl RsKeywordCompletionProviderExt for InsertionContext<'_> {
    fn add_suffix(&mut self, suffix: &str) {
        todo!()
    }
}

const ALWAYS_NEEDS_SPACE: &[&str] = &[
    "as", "crate", "const", "async", "enum", "extern", "fn", "for", "impl", "let", "mod", "mut",
    "static", "struct", "trait", "type", "union", "unsafe", "use", "where",
];

fn add_insertion_handler(
    db: &RoverDb,
    keyword: &str,
    builder: LookupElement,
    parameters: &CompletionParameters,
) -> LookupElement {
    todo!()
}
