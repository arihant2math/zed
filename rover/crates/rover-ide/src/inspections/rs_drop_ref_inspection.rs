//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDropRefInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsCallExpr;
use rover_syntax::red::SyntaxElement;

use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks for calls to `std::mem::drop` with a reference instead of an owned value. Analogue
/// of Clippy's `drop_ref`.
///
/// Quick fix: Use the owned value as the argument.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDropRefInspection;

impl RsDropRefInspection {
    pub fn inspect_expr(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsCallExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsDropRefInspection {
    fn short_name(&self) -> &'static str {
        "RsDropRef"
    }

    fn display_name(&self) -> String {
        RsBundle::message("drop.reference", &[])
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
    inspection: &'a RsDropRefInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}
