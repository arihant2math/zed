//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsVisibilityCompletionProvider.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the visibility modifiers `pub`, `pub(crate)`, `pub(super)` and `pub()`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsVisibilityCompletionProvider;

impl CompletionProvider for RsVisibilityCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let items = [
            ("pub", KeywordKind::Pub),
            ("pub(crate)", KeywordKind::PubCrate),
            ("pub(super)", KeywordKind::PubCrate),
        ];
        for (name, priority) in items {
            result.add_element(
                LookupElement::create(name)
                    .bold()
                    .with_insert_handler(move_caret_after_space)
                    .to_keyword_element(priority),
            );
        }
        result.add_element(
            LookupElement::create("pub()")
                .bold()
                .with_insert_handler(move_caret_into_parentheses)
                .to_keyword_element(KeywordKind::PubParens),
        );
    }
}

fn move_caret_after_space(context: &mut InsertionContext<'_>, _: &LookupElement) {
    insert_space_if_needed(context);
    let offset = context.selection_end_offset();
    context.editor.move_caret_to_offset(offset);
}

fn move_caret_into_parentheses(context: &mut InsertionContext<'_>, _: &LookupElement) {
    let offset = context.selection_end_offset();
    insert_space_if_needed(context);
    context
        .editor
        .move_caret_to_offset(offset - TextSize::new(1));
}

/// Inserts a space after the completed item if it's not already present.
fn insert_space_if_needed(context: &mut InsertionContext<'_>) {
    let offset = context.selection_end_offset();
    let has_space = context
        .document()
        .text()
        .as_bytes()
        .get(usize::from(offset))
        == Some(&b' ');
    if !has_space && let Err(error) = context.editor.insert_string(offset, " ") {
        tracing::warn!("cannot insert a space after the visibility: {error}");
    }
}
