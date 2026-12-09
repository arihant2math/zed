//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsPathStatementsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsStmtRsExprStmtExt as _;
use rover_core::types::extensions::{ExtensionsRsElementExt as _, ExtensionsRsExprExt as _};
use rover_core::types::infer::needs_drop::NeedsDropExt as _;
use rover_core::utils::evaluation::ThreeValuedLogic;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsExprStmt;
use rover_syntax::red::SyntaxElement;

use crate::fixes::{RemoveElementFix, SubstituteTextFix};
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Analogue of rustc's `path_statements`: reports statements consisting of a path only, which
/// either have no effect or drop the value.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsPathStatementsInspection;

impl RsPathStatementsInspection {
    fn visit_expr_stmt(
        &self,
        db: &RoverDb,
        expr_stmt: &PsiNode<RsExprStmt>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let Some(expr) = expr_stmt.expr(db) else {
            return;
        };
        if expr.kind() != SyntaxKind::PATH_EXPR || expr_stmt.is_tail_stmt(db) {
            return;
        }
        let Some(element) = AnyRsElement::from_psi_node(expr.upcast()) else {
            return;
        };
        let needs_drop = expr.impl_lookup(db).needs_drop(&expr.type_(db), &element);
        let (description, fixes): (String, Vec<Box<dyn LocalQuickFix>>) = match needs_drop {
            ThreeValuedLogic::True => {
                let text = expr.text(db);
                let fix = expr.containing_file(db).and_then(|file| {
                    SubstituteTextFix::replace(
                        db,
                        RsBundle::message(
                            "intention.name.use.drop.to.clarify.intent.drop",
                            &[&text],
                        ),
                        &file,
                        expr.text_range(),
                        format!("drop({text})"),
                    )
                });
                (
                    RsBundle::message(
                        "inspection.PathStatementsInspection.description.drops.value",
                        &[],
                    ),
                    fix.into_iter().map(|fix| Box::new(fix) as _).collect(),
                )
            }
            ThreeValuedLogic::False => (
                RsBundle::message(
                    "inspection.PathStatementsInspection.description.no.effect",
                    &[],
                ),
                vec![Box::new(RemoveElementFix::with_element_text(
                    SyntaxElement::Node(expr_stmt.syntax(db)),
                ))],
            ),
            ThreeValuedLogic::Unknown => return,
        };
        self.register_lint_problem(
            db,
            holder,
            expr_stmt,
            description,
            RsLintHighlightingType::WEAK_WARNING,
            fixes,
        );
    }
}

impl RsLocalInspectionTool for RsPathStatementsInspection {
    fn short_name(&self) -> &'static str {
        "RsPathStatements"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.path.statements.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(expr_stmt) = node_of::<RsExprStmt>(element) {
            self.visit_expr_stmt(db, &expr_stmt, holder);
        }
    }
}

impl RsLintInspection for RsPathStatementsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::PathStatements)
    }
}
