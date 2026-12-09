//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDiagnosticBasedInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::AnyRsInferenceContextOwner;
use rover_core::utils::rs_diagnostic::RsDiagnosticInspectionClass;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// An inspection reporting the diagnostics of type inference attributed to it.
pub trait RsDiagnosticBasedInspection: RsLocalInspectionTool {
    /// The class the reported diagnostics are attributed to, see
    /// [`RsDiagnostic::inspection_class`](rover_core::utils::rs_diagnostic::RsDiagnostic::inspection_class).
    fn inspection_class(&self) -> RsDiagnosticInspectionClass;
}

/// Reports type inference diagnostics that are not reliable enough to be enabled by default.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExperimentalChecksInspection;

impl RsDiagnosticBasedInspection for RsExperimentalChecksInspection {
    fn inspection_class(&self) -> RsDiagnosticInspectionClass {
        RsDiagnosticInspectionClass::RsExperimentalChecksInspection
    }
}

impl RsLocalInspectionTool for RsExperimentalChecksInspection {
    fn short_name(&self) -> &'static str {
        "RsExperimentalChecks"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.experimental.checks.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn is_enabled_by_default(&self) -> bool {
        false
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            holder,
            inspection_class: self.inspection_class(),
        }
        .visit(db, element);
    }
}

/// Reports type mismatches found by type inference.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTypeCheckInspection;

impl RsDiagnosticBasedInspection for RsTypeCheckInspection {
    fn inspection_class(&self) -> RsDiagnosticInspectionClass {
        RsDiagnosticInspectionClass::RsTypeCheckInspection
    }
}

impl RsLocalInspectionTool for RsTypeCheckInspection {
    fn short_name(&self) -> &'static str {
        "RsTypeCheck"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.type.check.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            holder,
            inspection_class: self.inspection_class(),
        }
        .visit(db, element);
    }
}

/// Visits the inference context owners (functions, constants, const parameters, array types,
/// paths, enum variant discriminants and default parameter values).
struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
    inspection_class: RsDiagnosticInspectionClass,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}

/// Reports the diagnostics of the inference of `element` attributed to `inspection_class`.
fn collect_diagnostics(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &AnyRsInferenceContextOwner,
    inspection_class: RsDiagnosticInspectionClass,
) {
    todo!()
}
