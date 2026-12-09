//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnusedLabelsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLabelDecl;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Analogue of rustc's `unused_labels`.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnusedLabelsInspection;

impl RsUnusedLabelsInspection {
    fn visit_label_decl(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsLabelDecl>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnusedLabelsInspection {
    fn short_name(&self) -> &'static str {
        "RsUnusedLabels"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unused.labels.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(label_decl) = node_of::<RsLabelDecl>(element) {
            self.visit_label_decl(db, &label_decl, holder);
        }
    }
}

impl RsLintInspection for RsUnusedLabelsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedLabels)
    }
}
