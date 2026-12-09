//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsBorrowCheckerInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsFunction};
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Reports mutable borrows of immutable bindings, uses of moved values and of possibly
/// uninitialized variables, and invalid moves.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsBorrowCheckerInspection;

impl RsLocalInspectionTool for RsBorrowCheckerInspection {
    fn short_name(&self) -> &'static str {
        "RsBorrowChecker"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.borrow.checker.display.name", &[])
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
        todo!()
    }
}

impl Visitor<'_, '_> {
    /// Reports the errors found by the MIR borrow checker if the corresponding experimental
    /// features are enabled.
    fn visit_function_using_mir(
        &mut self,
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> MirAnalysisStatus {
        todo!()
    }
}

/// Which analyses of a function were done by the MIR borrow checker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct MirAnalysisStatus {
    analyzed_moves: bool,
    analyzed_uninit: bool,
}

impl MirAnalysisStatus {
    const NONE: MirAnalysisStatus = MirAnalysisStatus {
        analyzed_moves: false,
        analyzed_uninit: false,
    };
}

fn register_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    expr: &PsiNode<RsExpr>,
    name_expr: &PsiNode<RsExpr>,
) {
    todo!()
}

fn register_use_of_moved_value_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    use_: &AnyRsElement,
) {
    todo!()
}

fn register_move_problem(db: &RoverDb, holder: &mut RsProblemsHolder<'_>, element: &AnyRsElement) {
    todo!()
}

fn register_use_of_uninitialized_variable_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    use_: &AnyRsElement,
) {
    todo!()
}

/// Whether calling the method `fn_` on `receiver` borrows an immutable binding mutably.
fn check_method_requires_mutable(
    db: &RoverDb,
    receiver: &PsiNode<RsExpr>,
    fn_: &PsiNode<RsFunction>,
) -> bool {
    todo!()
}
