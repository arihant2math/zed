//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongGenericParametersNumberInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, AnyRsGenericParameter, RsAbstractable, RsGenericDeclaration,
};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Inspection that detects the E0049 error: trait members implemented with a different number
/// of type or const parameters than declared in the trait.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongGenericParametersNumberInspection;

impl RsWrongGenericParametersNumberInspection {
    /// Compares the number of parameters of `item` (a method or an associated type) selected
    /// by `get_parameters` with that of the trait member it implements. `param_type` is `type`
    /// or `const`.
    fn check_parameters<T: RsAbstractable + RsGenericDeclaration>(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        item: &T,
        param_type: &str,
        get_parameters: fn(&RoverDb, &AnyRsGenericDeclaration) -> Vec<AnyRsGenericParameter>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsWrongGenericParametersNumberInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongGenericParametersNumber"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.wrong.generic.parameters.number.display.name",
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
    inspection: &'a RsWrongGenericParametersNumberInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}
