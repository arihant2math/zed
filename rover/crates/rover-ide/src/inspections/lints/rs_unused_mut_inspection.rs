//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnusedMutInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBindingMode, RsUnaryExpr};
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports `mut` on bindings that are never mutated (`unused_mut`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnusedMutInspection;

impl RsUnusedMutInspection {
    fn visit_binding_mode(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsBindingMode>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }

    /// Whether the usage of a binding whose path is `occurrence` requires the binding to be
    /// mutable. Usages that cannot be analyzed are assumed to require it.
    pub fn check_occurrence_need_mutable(
        &self,
        db: &RoverDb,
        occurrence: &PsiNode<RsNode>,
    ) -> bool {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnusedMutInspection {
    fn short_name(&self) -> &'static str {
        "RsUnusedMut"
    }

    fn display_name(&self) -> String {
        RsBundle::message("no.mutable.required", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(binding_mode) = node_of::<RsBindingMode>(element) {
            self.visit_binding_mode(db, &binding_mode, holder);
        }
    }
}

impl RsLintInspection for RsUnusedMutInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedMut)
    }
}

/// `&mut expr`
fn is_mutable(db: &RoverDb, expr: &PsiNode<RsUnaryExpr>) -> bool {
    todo!()
}
