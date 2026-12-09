//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDoubleNegInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxElement;

use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks for usage of double negation, which is a no-op in Rust but might be misleading for
/// programmers with background in languages that have prefix operators.
///
/// Analogue of Clippy's `double_neg`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDoubleNegInspection;

impl RsLocalInspectionTool for RsDoubleNegInspection {
    fn short_name(&self) -> &'static str {
        "RsDoubleNeg"
    }

    fn display_name(&self) -> String {
        RsBundle::message("double.negation", &[])
    }

    fn is_syntax_only(&self) -> bool {
        true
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

/// Whether `expr` is a unary minus expression.
fn is_negation(db: &RoverDb, expr: Option<&PsiNode<RsExpr>>) -> bool {
    todo!()
}
