//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsMainFunctionNotFoundInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};

/// Detects crate roots of binary crates without a `main` function (E0601).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMainFunctionNotFoundInspection;

impl RsLocalInspectionTool for RsMainFunctionNotFoundInspection {
    fn short_name(&self) -> &'static str {
        "RsMainFunctionNotFound"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.main.function.not.found.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        todo!()
    }
}

/// Reports `file` if it is the root of a crate that must have a `main` function but has
/// none.
fn visit_file(db: &RoverDb, file: &RsFile, holder: &mut RsProblemsHolder<'_>) {
    todo!()
}
