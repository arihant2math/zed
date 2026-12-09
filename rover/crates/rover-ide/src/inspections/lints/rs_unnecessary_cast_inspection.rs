//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnnecessaryCastInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::types::extensions::{ExtensionsRsExprExt as _, ExtensionsRsTypeReferenceExt as _};
use rover_core::types::infer::FoldExt as _;
use rover_core::types::ty::{Ty, TyKind, TypeVisitable as _, TypeVisitor};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCastExpr, RsExpr};
use rover_syntax::literal::{RsLitExprExt as _, RsLiteralKindKind};
use rover_syntax::red::SyntaxElement;

use crate::fixes::remove_cast_fix::RemoveCastFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Analogue of Clippy's `unnecessary_cast`: reports casts of an expression to its own type.
///
/// Casts involving type aliases are not reported: an alias like `c_ulong` may be a different
/// type on another platform, and an alias like `type AudioFloat = f32` may change during
/// development while `0.0 as AudioFloat` stays correct. Casts of unsuffixed number literals are
/// not reported either: removing `as i32` from `let a = 1 as i32` may change the inferred type
/// of `a`.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnnecessaryCastInspection;

impl RsUnnecessaryCastInspection {
    fn visit_cast_expr(
        &self,
        db: &RoverDb,
        cast_expr: &PsiNode<RsCastExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let cast = cast_expr.syntax_node(db);
        let (Some(type_reference), Some(expr)) = (cast.type_reference(), cast.expr()) else {
            return;
        };
        let type_reference_type = PsiNode::new(type_reference.clone()).raw_type(db);
        let expr = PsiNode::new(expr);
        let expr_type = expr.type_(db);

        if is_alias(&type_reference_type) || is_alias(&expr_type) {
            return;
        }

        if contains_unknown(&type_reference_type) || contains_unknown(&expr_type) {
            return;
        }

        if is_unsuffixed_number(db, &expr) {
            return;
        }

        if expr_type.is_equivalent_to(Some(&type_reference_type)) {
            let Some(as_) = cast.as_() else {
                return;
            };
            let cast_start = cast.syntax().text_range().start();
            let range = TextRange::new(
                as_.text_range().start() - cast_start,
                type_reference.syntax().text_range().end() - cast_start,
            );
            let fixes: Vec<Box<dyn LocalQuickFix>> =
                vec![Box::new(RemoveCastFix::new(db, cast_expr.clone()))];
            self.register_lint_problem_with_range_in_element(
                db,
                holder,
                cast_expr,
                RsBundle::message("inspection.message.unnecessary.cast", &[]),
                range,
                RsLintHighlightingType::UNUSED_SYMBOL,
                fixes,
            );
        }
    }
}

impl RsLocalInspectionTool for RsUnnecessaryCastInspection {
    fn short_name(&self) -> &'static str {
        "RsUnnecessaryCast"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unnecessary.cast.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(cast_expr) = node_of::<RsCastExpr>(element) {
            self.visit_cast_expr(db, &cast_expr, holder);
        }
    }
}

impl RsLintInspection for RsUnnecessaryCastInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnnecessaryCast)
    }
}

/// Whether `ty` or any type inside it is named by a type alias.
fn is_alias(ty: &Ty) -> bool {
    struct AliasVisitor;

    impl TypeVisitor for AliasVisitor {
        fn visit_ty(&mut self, ty: &Ty) -> bool {
            ty.aliased_by().is_some() || ty.super_visit_with(self)
        }
    }

    ty.visit_with(&mut AliasVisitor)
}

fn is_unsuffixed_number(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    let RsExpr::LitExpr(lit_expr) = expr.syntax_node(db) else {
        return false;
    };
    let Some(kind) = lit_expr.kind() else {
        return false;
    };
    kind.kind != RsLiteralKindKind::Boolean && kind.suffix().is_none()
}

fn contains_unknown(ty: &Ty) -> bool {
    ty.contains_ty_of_class(|ty| matches!(ty.kind(), TyKind::Unknown))
}
