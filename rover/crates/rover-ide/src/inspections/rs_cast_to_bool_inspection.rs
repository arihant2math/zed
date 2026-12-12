//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsCastToBoolInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::types::extensions::{ExtensionsRsExprExt, ExtensionsRsTypeReferenceExt};
use rover_core::types::ty::TyKind;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsCastExpr;
use rover_syntax::red::SyntaxElement;

use crate::fixes::compare_with_zero_fix::CompareWithZeroFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects casts of primitive non-`bool` values to `bool` (E0054).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCastToBoolInspection;

impl RsLocalInspectionTool for RsCastToBoolInspection {
    fn short_name(&self) -> &'static str {
        "RsCastToBool"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.cast.to.bool.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        let Some(cast_expr) =
            PsiNode::<RsCastExpr>::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
        else {
            return;
        };
        let (Some(expr), Some(type_reference)) = (cast_expr.expr(db), cast_expr.type_reference(db))
        else {
            return;
        };

        // It is allowed to cast a bool to a bool, so if the expression's type is of bool, ignore this cast.
        // Casts from non-primitive types (and the unit type) emit another error, so we ignore those as well.
        let expr_type = expr.type_(db);
        if matches!(expr_type.kind(), TyKind::Bool(_))
            || !expr_type.is_primitive()
            || expr_type.is_unit()
        {
            return;
        }

        if matches!(type_reference.norm_type(db).kind(), TyKind::Bool(_)) {
            let diagnostic = RsDiagnostic::new(
                cast_expr.node_key(),
                RsDiagnosticKind::CastAsBoolError {
                    cast_expr: cast_expr.clone(),
                },
            );
            let prepared = diagnostic.prepare(db);
            let highlight_type = match prepared.severity {
                Severity::Info => ProblemHighlightType::Information,
                Severity::Warn => ProblemHighlightType::Warning,
                Severity::Error => ProblemHighlightType::GenericError,
                Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
            };
            let fixes: Vec<Box<dyn LocalQuickFix>> =
                CompareWithZeroFix::create_if_compatible(db, &cast_expr)
                    .into_iter()
                    .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
                    .collect();
            self.holder.register_problem_with_highlight_type(
                db,
                &cast_expr,
                prepared.full_description(),
                highlight_type,
                fixes,
            );
        }
    }
}
