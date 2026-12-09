//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsAssignToImmutableInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsExprExt, RsUnaryExprExt, unwrap_paren_exprs};
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::ty::TyKind;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsDotExpr, RsExpr, RsIndexExpr, RsUnaryExpr};
use rover_syntax::red::SyntaxElement;

use crate::fixes::add_mutable_fix::AddMutableFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects assignments to fields, indexed contents and dereferences of immutable bindings
/// (E0594).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAssignToImmutableInspection;

impl RsLocalInspectionTool for RsAssignToImmutableInspection {
    fn short_name(&self) -> &'static str {
        "RsAssignToImmutable"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.assign.to.immutable.display.name", &[])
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
        let Some(expr) = element
            .as_node()
            .and_then(|node| RsBinaryExpr::cast(node.clone()))
        else {
            return;
        };
        let expr = PsiNode::new(expr);
        if expr
            .cast::<RsExpr>()
            .is_some_and(|it| it.is_assign_binary_expr(db))
        {
            check_assignment(db, &expr, self.holder);
        }
    }
}

fn check_assignment(db: &RoverDb, expr: &PsiNode<RsBinaryExpr>, holder: &mut RsProblemsHolder<'_>) {
    let Some(left) = expr.left(db) else {
        return;
    };
    let left = unwrap_paren_exprs(db, &left);
    if !left.is_immutable(db) {
        return;
    }
    let Some(expr_) = expr.cast::<RsExpr>() else {
        return;
    };

    if let Some(dot_expr) = left.cast::<RsDotExpr>() {
        let assignee = dot_expr.expr(db);
        register_problem(
            db,
            holder,
            "field of immutable binding",
            &expr_,
            assignee.as_ref(),
        );
    } else if let Some(index_expr) = left.cast::<RsIndexExpr>() {
        let assignee = index_expr.expr_list(db).into_iter().next();
        register_problem(
            db,
            holder,
            "indexed content of immutable binding",
            &expr_,
            assignee.as_ref(),
        );
    } else if let Some(unary_expr) = left.cast::<RsUnaryExpr>()
        && unary_expr.is_dereference(db)
    {
        register_dereference_problem(db, &unary_expr, holder, expr);
    }
}

fn register_dereference_problem(
    db: &RoverDb,
    left: &PsiNode<RsUnaryExpr>,
    holder: &mut RsProblemsHolder<'_>,
    expr: &PsiNode<RsBinaryExpr>,
) {
    let Some(expr) = expr.cast::<RsExpr>() else {
        return;
    };
    let Some(operand) = left.expr(db) else {
        return;
    };
    match operand.type_(db).kind() {
        TyKind::Reference(_) => {
            register_problem(db, holder, "immutable borrowed content", &expr, None)
        }
        TyKind::Pointer(_) => register_problem(
            db,
            holder,
            "immutable dereference of raw pointer",
            &expr,
            None,
        ),
        _ => {}
    }
}

/// Reports the assignment `expr`, offering to make the binding of `assignee_expr` mutable.
fn register_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    message: &str,
    expr: &PsiNode<RsExpr>,
    assignee_expr: Option<&PsiNode<RsExpr>>,
) {
    let fix = assignee_expr.and_then(|it| AddMutableFix::create_if_compatible(db, it));
    let diagnostic = RsDiagnostic::new(
        expr.node_key(),
        RsDiagnosticKind::CannotAssignToImmutable {
            message: message.to_owned(),
            fix: None,
        },
    );
    let prepared = diagnostic.prepare(db);
    let highlight_type = match prepared.severity {
        Severity::Info => ProblemHighlightType::Information,
        Severity::Warn => ProblemHighlightType::Warning,
        Severity::Error => ProblemHighlightType::GenericError,
        Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
    };
    let fixes: Vec<Box<dyn LocalQuickFix>> = fix
        .into_iter()
        .map(|it| Box::new(it) as Box<dyn LocalQuickFix>)
        .collect();
    holder.register_problem_with_highlight_type(
        db,
        expr,
        prepared.full_description(),
        highlight_type,
        fixes,
    );
}
