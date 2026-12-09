//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongGenericArgumentsOrderInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsMethodOrPath;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Inspection that detects the E0747 error: generic arguments provided in the wrong order.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongGenericArgumentsOrderInspection;

impl RsWrongGenericArgumentsOrderInspection {
    /// Generic declaration checks don't apply to `Fn` traits and `Self`.
    fn is_path_valid(&self, db: &RoverDb, path: Option<&PsiNode<RsPath>>) -> bool {
        todo!()
    }

    fn check_generic_arguments(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        element: &AnyRsMethodOrPath,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsWrongGenericArgumentsOrderInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongGenericArgumentsOrder"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.wrong.generic.arguments.order.display.name",
            &[],
        )
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            inspection: self,
            holder,
        }
        .visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    inspection: &'a RsWrongGenericArgumentsOrderInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}
