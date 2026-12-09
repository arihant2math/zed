//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsUnsafeExpressionAnnotator.kt

use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCallExpr, RsDotExpr, RsMacroExpr, RsPathExpr, RsUnaryExpr};
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, RsAnnotationHolder};

const UNSAFE_MACRO_LIST: &[&str] = &["asm"];

/// Highlights unsafe operations inside unsafe contexts and reports them outside of them: calls
/// of unsafe functions, uses of mutable and extern statics, union field accesses, raw pointer
/// dereferences and unsafe built-in macros.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsUnsafeExpressionAnnotator;

impl RsUnsafeExpressionAnnotator {
    pub fn check_dot_expr(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsDotExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        todo!()
    }

    pub fn check_call(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsCallExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        todo!()
    }

    pub fn check_path_expr(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsPathExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        todo!()
    }

    pub fn check_unary(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsUnaryExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        todo!()
    }

    pub fn check_macro_expr(
        &self,
        db: &RoverDb,
        macro_expr: &PsiNode<RsMacroExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        todo!()
    }
}

impl AnnotatorBase for RsUnsafeExpressionAnnotator {
    const NAME: &'static str = "RsUnsafeExpressionAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}
