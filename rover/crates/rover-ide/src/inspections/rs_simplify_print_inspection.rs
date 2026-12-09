//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsSimplifyPrintInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFormatMacroArg, RsFormatMacroArgument, RsMacroCall};
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Replaces `println!("")` with `println!()`, available since Rust 1.14.0.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSimplifyPrintInspection;

impl RsLocalInspectionTool for RsSimplifyPrintInspection {
    fn short_name(&self) -> &'static str {
        "RsSimplifyPrint"
    }

    fn display_name(&self) -> String {
        RsBundle::message("println.usage", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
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

/// Removes the empty string argument of the macro call.
struct RemoveUnnecessaryPrintlnArgument {
    element: PsiNode<RsMacroCall>,
}

impl LocalQuickFix for RemoveUnnecessaryPrintlnArgument {
    fn name(&self) -> String {
        RsBundle::message("intention.name.remove.unnecessary.argument", &[])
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

/// The only argument of the format macro call if it is an empty string literal.
fn empty_string_arg(
    db: &RoverDb,
    arg: &PsiNode<RsFormatMacroArgument>,
) -> Option<PsiNode<RsFormatMacroArg>> {
    todo!()
}
