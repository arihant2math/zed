//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsAssertEqualInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsAssertMacroArgument, RsBinaryExpr, RsExpr, RsMacroCall};
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests replacing `assert!(a == b)` with `assert_eq!(a, b)` (and `assert!(a != b)` with
/// `assert_ne!(a, b)`).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAssertEqualInspection;

impl RsLocalInspectionTool for RsAssertEqualInspection {
    fn short_name(&self) -> &'static str {
        "RsAssertEqual"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.assert.equal.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

pub struct RsAssertEqualInspectionTestmarks;

impl RsAssertEqualInspectionTestmarks {
    pub const PARTIAL_EQ_TRAIT_IS_NOT_IMPLEMENTED: Testmark =
        Testmark::new("PartialEqTraitIsNotImplemented");
    pub const DEBUG_TRAIT_IS_NOT_IMPLEMENTED: Testmark =
        Testmark::new("DebugTraitIsNotImplemented");
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}

/// Whether both operands implement `Debug` (required by `assert_eq!`) and can be compared.
fn is_expr_suitable(db: &RoverDb, expr: &PsiNode<RsBinaryExpr>) -> bool {
    todo!()
}

/// Replaces `assert!` with `assert_eq!` or `assert_ne!`.
struct SpecializedAssertQuickFix {
    element: PsiNode<RsMacroCall>,
    assert_name: &'static str,
}

impl SpecializedAssertQuickFix {
    fn compared_assert_args(
        &self,
        db: &RoverDb,
        arg: &PsiNode<RsAssertMacroArgument>,
    ) -> Option<(PsiNode<RsExpr>, PsiNode<RsExpr>)> {
        todo!()
    }
}

impl LocalQuickFix for SpecializedAssertQuickFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.convert.to.macro", &[&self.assert_name])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
