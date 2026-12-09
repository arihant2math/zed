//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsExpressionAnnotator.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{AnyRsFieldDecl, AnyRsFieldsOwner};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructLiteralBody;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

/// Reports redundant parentheses and unknown, duplicated and missing fields of struct literals.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExpressionAnnotator;

impl AnnotatorBase for RsExpressionAnnotator {
    const NAME: &'static str = "RsExpressionAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}

/// The fields of `decl` not initialized in the struct literal body `expr`.
pub fn calculate_missing_fields(
    db: &RoverDb,
    expr: &PsiNode<RsStructLiteralBody>,
    decl: &AnyRsFieldsOwner,
) -> Vec<AnyRsFieldDecl> {
    todo!()
}
