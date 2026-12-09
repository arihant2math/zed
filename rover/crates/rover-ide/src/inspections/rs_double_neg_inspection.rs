//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDoubleNegInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsUnaryExpr};
use rover_syntax::red::SyntaxElement;

use crate::fixes::replace_inc_dec_operator_fix::ReplaceIncDecOperatorFix;
use crate::framework::action::LocalQuickFix;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks for usage of double negation, which is a no-op in Rust but might be misleading for
/// programmers with background in languages that have prefix operators.
///
/// Analogue of Clippy's `double_neg`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDoubleNegInspection;

impl RsLocalInspectionTool for RsDoubleNegInspection {
    fn short_name(&self) -> &'static str {
        "RsDoubleNeg"
    }

    fn display_name(&self) -> String {
        RsBundle::message("double.negation", &[])
    }

    fn is_syntax_only(&self) -> bool {
        true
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
            .and_then(|node| RsUnaryExpr::cast(node.clone()))
        else {
            return;
        };
        let Some(minus) = expr.minus() else {
            return;
        };
        let expr = PsiNode::new(expr);
        if !is_negation(db, expr.expr(db).as_ref()) {
            return;
        }
        let fixes: Vec<Box<dyn LocalQuickFix>> =
            ReplaceIncDecOperatorFix::create(db, &SyntaxElement::Token(minus))
                .into_iter()
                .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
                .collect();
        self.holder.register_problem(
            db,
            &expr,
            RsBundle::message(
                "inspection.message.x.could.be.misinterpreted.as.pre.decrement.but.effectively.no.op",
                &[],
            ),
            fixes,
        );
    }
}

/// Whether `expr` is a unary minus expression.
fn is_negation(db: &RoverDb, expr: Option<&PsiNode<RsExpr>>) -> bool {
    expr.and_then(|expr| expr.cast::<RsUnaryExpr>())
        .and_then(|unary| unary.try_syntax_node(db))
        .is_some_and(|unary| unary.minus().is_some())
}
