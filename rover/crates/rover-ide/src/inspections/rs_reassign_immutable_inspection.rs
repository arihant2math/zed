//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsReassignImmutableInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::RsExprExt;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr, RsLetDecl};
use rover_syntax::red::SyntaxElement;

use crate::fixes::add_mutable_fix::AddMutableFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects reassignments of immutable bindings (E0384).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsReassignImmutableInspection;

impl RsLocalInspectionTool for RsReassignImmutableInspection {
    fn short_name(&self) -> &'static str {
        "RsReassignImmutable"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.reassign.immutable.display.name", &[])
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
        let Some(binary) = element
            .as_node()
            .and_then(|node| RsBinaryExpr::cast(node.clone()))
        else {
            return;
        };
        let Some(left) = binary.left().map(PsiNode::new) else {
            return;
        };
        if !left.is_immutable(db) {
            return;
        }
        let expr = PsiNode::new(RsExpr::BinaryExpr(binary));
        if !expr.is_assign_binary_expr(db) || left.kind() != SyntaxKind::PATH_EXPR {
            return;
        }
        // TODO: perform some kind of data-flow analysis
        let let_decl = left
            .declaration(db)
            .and_then(|declaration| declaration.ancestor_strict::<PsiNode<RsLetDecl>>(db));
        match let_decl {
            None => register_problem(db, self.holder, &expr, &left),
            // this brings false-negative, because it doesn't check initialization properly:
            // let x; x = 1;
            // x = 2; <-- reassignment of immutable `x`, but the problem did not register
            Some(let_decl) => {
                if let_decl.syntax_node(db).eq().is_some() {
                    register_problem(db, self.holder, &expr, &left);
                }
            }
        }
    }
}

/// Reports the reassignment `expr`, offering to make the binding of `name_expr` mutable.
fn register_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    expr: &PsiNode<RsExpr>,
    name_expr: &PsiNode<RsExpr>,
) {
    let fixes = AddMutableFix::create_if_compatible(db, name_expr)
        .into_iter()
        .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
        .collect();
    let diagnostic = RsDiagnostic::new(
        expr.node_key(),
        RsDiagnosticKind::CannotReassignToImmutable { fix: None },
    );
    let prepared = diagnostic.prepare(db);
    let highlight_type = match prepared.severity {
        Severity::Info => ProblemHighlightType::Information,
        Severity::Warn => ProblemHighlightType::Warning,
        Severity::Error => ProblemHighlightType::GenericError,
        Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
    };
    holder.register_problem_with_highlight_type(
        db,
        expr,
        prepared.full_description(),
        highlight_type,
        fixes,
    );
}
