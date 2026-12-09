//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsWhileTrueLoopInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsWhileExpr;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports `while true` loops that should be written as `loop` (`while_true`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsWhileTrueLoopInspection;

impl RsWhileTrueLoopInspection {
    fn visit_while_expr(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsWhileExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsWhileTrueLoopInspection {
    fn short_name(&self) -> &'static str {
        "RsWhileTrueLoop"
    }

    fn display_name(&self) -> String {
        RsBundle::message("while.true.loop", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(while_expr) = node_of::<RsWhileExpr>(element) {
            self.visit_while_expr(db, &while_expr, holder);
        }
    }
}

impl RsLintInspection for RsWhileTrueLoopInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::WhileTrue)
    }
}

/// Replaces `'label: while true { .. }` with `'label: loop { .. }`.
struct UseLoopFix {
    element: PsiNode<RsWhileExpr>,
}

impl LocalQuickFix for UseLoopFix {
    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.use.loop", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
