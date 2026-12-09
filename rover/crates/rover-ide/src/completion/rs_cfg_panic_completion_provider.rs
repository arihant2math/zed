//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCfgPanicCompletionProvider.kt

use rover_base::text::TextSize;
use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::literal::RsLitExprExt;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::token_type::RS_ALL_STRING_LITERALS;

use crate::completion::lookup_elements::LookupElementsInsertionContextExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertHandler, InsertionContext,
    LookupElement,
};

/// Completes the values of `cfg(panic = "...")`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCfgPanicCompletionProvider;

impl CompletionProvider for RsCfgPanicCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for value in ["abort", "unwind"] {
            result.add_element(
                LookupElement::create(value).with_insert_handler(RustStringLiteralInsertionHandler),
            );
        }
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
    fn handle_insert(&self, context: &mut InsertionContext<'_>, _item: &LookupElement) {
        let has_quotes = context
            .get_element_of_type::<PsiNode<RsLitExpr>>(false)
            .and_then(|literal| literal.as_ast().and_then(RsLitExprExt::kind))
            .is_some_and(|kind| RS_ALL_STRING_LITERALS.contains(kind.element_type.raw()));
        if has_quotes {
            return;
        }
        let start_offset = context.start_offset();
        insert_quote(context, start_offset);
        let selection_end_offset = context.selection_end_offset();
        insert_quote(context, selection_end_offset);
    }
}

fn insert_quote(context: &mut InsertionContext<'_>, offset: TextSize) {
    if let Err(error) = context.editor.insert_string(offset, "\"") {
        tracing::error!("failed to insert a quote around a completion item: {error:?}");
    }
}
