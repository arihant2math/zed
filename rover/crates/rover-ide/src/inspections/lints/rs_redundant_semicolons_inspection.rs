//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsRedundantSemicolonsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsStmt};
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Removes an empty statement together with the empty statements and whitespace following it.
struct FixRedundantSemicolons {
    element: PsiNode<RsStmt>,
}

impl LocalQuickFix for FixRedundantSemicolons {
    fn name(&self) -> String {
        RsBundle::message("inspection.RedundantSemicolons.fix.name", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Analogue of rustc's `redundant_semicolons`: reports sequences of empty statements.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsRedundantSemicolonsInspection;

impl RsRedundantSemicolonsInspection {
    fn visit_block(
        &self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }

    /// Reports the empty statements `stmts` collected so far, if any, and clears them.
    fn try_register_problem_and_clear_seq(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        block: &PsiNode<RsBlock>,
        stmts: &mut Vec<PsiNode<RsStmt>>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsRedundantSemicolonsInspection {
    fn short_name(&self) -> &'static str {
        "RsRedundantSemicolons"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.redundant.semicolons.display.name", &[])
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(block) = node_of::<RsBlock>(element) {
            self.visit_block(db, &block, holder);
        }
    }
}

impl RsLintInspection for RsRedundantSemicolonsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::RedundantSemicolons)
    }
}
