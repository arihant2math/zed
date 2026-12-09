//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnnecessaryQualificationsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports paths with qualifiers that can be removed without changing the resolved item
/// (`unused_qualifications`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnnecessaryQualificationsInspection;

impl RsUnnecessaryQualificationsInspection {
    fn visit_path(&self, db: &RoverDb, path: &PsiNode<RsPath>, holder: &mut RsProblemsHolder<'_>) {
        todo!()
    }

    /// Consider a path like `a::b::c::d`. We try to walk it from the "root" (the rightmost
    /// sub-path): first `d`, then `c::d`, then `b::c::d`, etc. Once we find a path that resolves
    /// to the same item and is shorter than the original path, we return the sub-path of the
    /// original path it corresponds to.
    fn get_unnecessarily_qualified_path(
        &self,
        db: &RoverDb,
        path: &PsiNode<RsPath>,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnnecessaryQualificationsInspection {
    fn short_name(&self) -> &'static str {
        "RsUnnecessaryQualifications"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unnecessary.qualifications.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(path) = node_of::<RsPath>(element) {
            self.visit_path(db, &path, holder);
        }
    }
}

impl RsLintInspection for RsUnnecessaryQualificationsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedQualifications)
    }
}

fn can_be_shortened(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    todo!()
}
