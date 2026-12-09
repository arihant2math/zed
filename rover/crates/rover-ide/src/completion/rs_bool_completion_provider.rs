//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsBoolCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::completion_utils::safe_get_original_or_self;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsPathExpr};
use rover_syntax::pattern::ProcessingContext;

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes `true` and `false` where a `bool` is expected.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsBoolCompletionProvider;

impl CompletionProvider for RsBoolCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(parent) = parameters.position.parent() else {
            return;
        };
        let parent = safe_get_original_or_self(db, &PsiNode::new(RsNode::from(parent)));
        let expected_ty = parent
            .ancestor_or_self::<PsiNode<RsPathExpr>>(db)
            .and_then(|path_expr| path_expr.cast::<RsExpr>())
            .and_then(|expr| expr.expected_type(db));
        if expected_ty.is_some_and(|ty| matches!(ty.kind(), TyKind::Bool(_) | TyKind::Unknown)) {
            for value in ["true", "false"] {
                result.add_element(
                    LookupElement::create(value)
                        .bold()
                        .to_keyword_element(KeywordKind::Keyword),
                );
            }
        }
    }
}

impl RsCompletionProvider for RsBoolCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        RsPsiPattern::simple_path_pattern().into()
    }
}
