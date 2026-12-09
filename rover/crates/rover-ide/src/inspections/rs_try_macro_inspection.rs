//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsTryMacroInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::macros::macro_expansion::MacroExpansionRsMacroCallExt;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsMacroCallExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::red::SyntaxElement;

use crate::fixes::change_try_macro_to_try_operator::ChangeTryMacroToTryOperator;
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests changing the `try!` macro to the `?` operator.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTryMacroInspection;

impl RsLocalInspectionTool for RsTryMacroInspection {
    fn short_name(&self) -> &'static str {
        "RsTryMacro"
    }

    fn display_name(&self) -> String {
        RsBundle::message("try.macro.usage", &[])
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
        let Some(call) = element
            .as_node()
            .and_then(|node| RsMacroCall::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        if !(call.is_expr_or_stmt_context(db) && call.is_std_try_macro(db)) {
            return;
        }
        self.holder.register_problem(
            db,
            &call,
            RsBundle::message(
                "inspection.message.try.macro.can.be.replaced.with.operator",
                &[],
            ),
            vec![Box::new(ChangeTryMacroToTryOperator::new(call.clone()))],
        );
    }
}
