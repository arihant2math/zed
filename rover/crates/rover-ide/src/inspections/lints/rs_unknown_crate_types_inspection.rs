//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnknownCrateTypesInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports unknown values of `#![crate_type = ".."]` (`unknown_crate_types`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnknownCrateTypesInspection;

impl RsUnknownCrateTypesInspection {
    pub const KNOWN_CRATE_TYPES: &'static [&'static str] = &[
        "bin",
        "lib",
        "dylib",
        "staticlib",
        "cdylib",
        "rlib",
        "proc-macro",
    ];

    fn visit_lit_expr(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsLitExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnknownCrateTypesInspection {
    fn short_name(&self) -> &'static str {
        "RsUnknownCrateTypes"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unknown.crate.types.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(lit_expr) = node_of::<RsLitExpr>(element) {
            self.visit_lit_expr(db, &lit_expr, holder);
        }
    }
}

impl RsLintInspection for RsUnknownCrateTypesInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnknownCrateTypes)
    }
}
