//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsConstReferStaticInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsConstContextKind;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Inspection that detects the E0013 error: constants referring to statics.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsConstReferStaticInspection;

impl RsLocalInspectionTool for RsConstReferStaticInspection {
    fn short_name(&self) -> &'static str {
        "RsConstReferStatic"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.const.refer.static.display.name", &[])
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

fn check_path_in_const_context(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    path: &PsiNode<RsPath>,
    const_context: RsConstContextKind,
) {
    todo!()
}
