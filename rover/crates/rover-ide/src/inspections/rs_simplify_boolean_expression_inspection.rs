//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsSimplifyBooleanExpressionInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxElement;

use crate::fixes::simplify_boolean_expression_fix::SimplifyBooleanExpressionFix;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;
use crate::utils::boolean_expr_simplifier::BooleanExprSimplifier;
use crate::utils::expr_utils::ExprUtilsRsExprExt;

/// Simplifies pure boolean expressions.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSimplifyBooleanExpressionInspection;

impl RsLocalInspectionTool for RsSimplifyBooleanExpressionInspection {
    fn short_name(&self) -> &'static str {
        "RsSimplifyBooleanExpression"
    }

    fn display_name(&self) -> String {
        RsBundle::message("intention.name.simplify.boolean.expression", &[])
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
        let Some(expr) = element
            .as_node()
            .and_then(|node| RsExpr::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        if expr.is_pure(db) == Some(true) && BooleanExprSimplifier::can_be_simplified(db, &expr) {
            self.holder.register_problem(
                db,
                &expr,
                RsBundle::message(
                    "inspection.message.boolean.expression.can.be.simplified",
                    &[],
                ),
                vec![Box::new(SimplifyBooleanExpressionFix::new(expr.clone()))],
            );
        }
    }
}
