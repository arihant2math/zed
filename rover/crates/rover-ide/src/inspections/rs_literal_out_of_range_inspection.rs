//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsLiteralOutOfRangeInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::TyInteger;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects integer literals out of the range of their type (for the types narrower than
/// `i32` and `u32`).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLiteralOutOfRangeInspection;

impl RsLocalInspectionTool for RsLiteralOutOfRangeInspection {
    fn short_name(&self) -> &'static str {
        "RsLiteralOutOfRange"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.literal.out.of.range.display.name", &[])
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

/// A fix changing the declared type of the binding or field initialized with `expr` to a type
/// that can hold `overflown_value`.
fn find_quick_fix(
    db: &RoverDb,
    expr: &PsiNode<RsLitExpr>,
    current_type: TyInteger,
    overflown_value: i64,
) -> Option<Box<dyn LocalQuickFix>> {
    todo!()
}

/// The first integer type from `current_type` on (in the order of [`TyInteger::VALUES`]) that
/// can hold `overflown_value`.
fn find_type_upgrade(current_type: TyInteger, overflown_value: i64) -> Option<TyInteger> {
    todo!()
}
