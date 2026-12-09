//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsCompileErrorMacroInspection.kt

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsLitExprExt, RsMacroCallExt, RsNamedElement};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, shift_into_element};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Reports the message of `compile_error!` calls of the standard library.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCompileErrorMacroInspection;

impl RsLocalInspectionTool for RsCompileErrorMacroInspection {
    fn short_name(&self) -> &'static str {
        "RsCompileErrorMacro"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.compile.error.macro.display.name", &[])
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
        let Some(node) = element.as_node() else {
            return;
        };
        let Some(call) =
            PsiNode::<RsMacroCall>::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
        else {
            return;
        };
        let Some(resolved_to) = call.resolve_to_macro(db) else {
            return;
        };
        if resolved_to.name(db).as_deref() != Some("compile_error")
            || RsElementExt::containing_crate(&resolved_to, db).origin() != PackageOrigin::Stdlib
        {
            return;
        }
        let syntax = call.syntax_node(db);
        let Some(macro_argument) = syntax.macro_argument() else {
            return;
        };
        let mut literals = macro_argument.lit_expr_list();
        let (Some(literal), None) = (literals.next(), literals.next()) else {
            return;
        };
        let Some(message) = PsiNode::new(literal).string_value(db) else {
            return;
        };
        let Some(path) = syntax.path() else {
            return;
        };
        let error_range = path
            .syntax()
            .text_range()
            .cover(macro_argument.syntax().text_range());
        let Some(error_range) = shift_into_element(error_range, &call) else {
            return;
        };
        self.holder.register_problem_with_range_in_element(
            db,
            &call,
            error_range,
            message,
            Vec::new(),
            true,
        );
    }
}
