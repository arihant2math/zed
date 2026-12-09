//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsLivenessInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::dfa::liveness::DeclarationKind;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsPatBinding};
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports parameters, variables and bindings that are never used (`unused_variables`), based on
/// the liveness analysis of function bodies.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsLivenessInspection;

impl RsLivenessInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        func: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }

    fn register_unused_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        binding: &PsiNode<RsPatBinding>,
        name: &str,
        kind: DeclarationKind,
        function: &PsiNode<RsFunction>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsLivenessInspection {
    fn short_name(&self) -> &'static str {
        "RsLiveness"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.liveness.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(func) = node_of::<RsFunction>(element) {
            self.visit_function(db, &func, holder);
        }
    }
}

impl RsLintInspection for RsLivenessInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedVariables)
    }
}
