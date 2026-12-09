//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsLambdaExprCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsPathExpr};
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext,
};

/// Completes a closure `|a, b| {}` with parameters suggested from the expected function type.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLambdaExprCompletionProvider;

impl CompletionProvider for RsLambdaExprCompletionProvider {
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

impl RsCompletionProvider for RsLambdaExprCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .with_super_parent(2, psi_element_of::<RsPathExpr>())
            .into()
    }
}

/// Runs a template over the parameters and the body of the inserted closure.
fn handle_insert(context: &mut InsertionContext<'_>) {
    todo!()
}

fn suggested_params(db: &RoverDb, param_types: &[Ty], context_expr: &PsiNode<RsExpr>) -> String {
    todo!()
}
