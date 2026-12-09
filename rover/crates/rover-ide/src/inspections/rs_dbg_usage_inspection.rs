//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDbgUsageInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Reports usages of the `dbg!` macro of the standard library.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDbgUsageInspection;

impl RsLocalInspectionTool for RsDbgUsageInspection {
    fn short_name(&self) -> &'static str {
        "RsDbgUsage"
    }

    fn display_name(&self) -> String {
        RsBundle::message("dbg.usage", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Information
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

/// Replaces `dbg!(expr)` with `expr`, keeping the caret at the same place of the expression.
struct RsRemoveDbgQuickFix {
    element: PsiNode<RsMacroCall>,
    is_on_the_fly: bool,
}

impl LocalQuickFix for RsRemoveDbgQuickFix {
    fn name(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.remove.dbg", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
