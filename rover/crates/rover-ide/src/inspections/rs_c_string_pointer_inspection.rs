//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsCStringPointerInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCallExpr, RsDotExpr, RsExpr, RsMethodCall};
use rover_syntax::literal::unescape_identifier;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects `CString::new(..).unwrap().as_ptr()`, a dangling pointer to a dropped temporary.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCStringPointerInspection;

impl RsLocalInspectionTool for RsCStringPointerInspection {
    fn short_name(&self) -> &'static str {
        "RsCStringPointer"
    }

    fn display_name(&self) -> String {
        RsBundle::message("unsafe.cstring.pointer", &[])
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
        let Some(as_ptr_call) = element
            .as_node()
            .and_then(|node| RsMethodCall::cast(node.clone()))
        else {
            return;
        };
        if !has_reference_name(&as_ptr_call, "as_ptr") {
            return;
        }

        let Some(as_ptr_dot_expr) = parent_dot_expr(&as_ptr_call) else {
            return;
        };
        let Some(unwrap_call) = as_ptr_dot_expr.expr().and_then(|expr| match expr {
            RsExpr::DotExpr(dot_expr) => dot_expr.method_call(),
            _ => None,
        }) else {
            return;
        };
        if !has_reference_name(&unwrap_call, "unwrap") {
            return;
        }

        let Some(RsExpr::CallExpr(ctor_expr)) =
            parent_dot_expr(&unwrap_call).and_then(|it| it.expr())
        else {
            return;
        };
        let Some(RsExpr::PathExpr(path_expr)) = RsCallExpr::expr(&ctor_expr) else {
            return;
        };
        let Some(path) = path_expr.path() else {
            return;
        };
        if path.identifier().is_some_and(|it| it.text() == "new")
            && path
                .path()
                .and_then(|it| it.identifier())
                .is_some_and(|it| it.text() == "CString")
        {
            let message = RsBundle::message("unsafe.cstring.pointer", &[]);
            let problem_element = PsiNode::new(RsNode::from(as_ptr_dot_expr.syntax().clone()));
            self.holder
                .register_problem(db, &problem_element, message, Vec::new());
        }
    }
}

fn has_reference_name(call: &RsMethodCall, name: &str) -> bool {
    call.identifier()
        .is_some_and(|it| unescape_identifier(it.text()) == name)
}

fn parent_dot_expr(call: &RsMethodCall) -> Option<RsDotExpr> {
    call.syntax()
        .parent()
        .and_then(|parent: SyntaxNode| RsDotExpr::cast(parent))
}
