//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsSimplifyPrintInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsMacroCallExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFormatMacroArg, RsFormatMacroArgument, RsMacroCall};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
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
        let Some(call) = element
            .as_node()
            .and_then(|node| RsMacroCall::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        let Some(format_macro_arg) = call
            .syntax_node(db)
            .format_macro_argument()
            .map(PsiNode::new)
        else {
            return;
        };
        if !call.macro_name(db).ends_with("println") {
            return;
        }
        if empty_string_arg(db, &format_macro_arg).is_none() {
            return;
        }
        self.holder.register_problem(
            db,
            &call,
            RsBundle::message(
                "inspection.message.println.macro.invocation.can.be.simplified",
                &[],
            ),
            vec![Box::new(RemoveUnnecessaryPrintlnArgument {
                element: call.clone(),
            })],
        );
    }
}

/// Removes the empty string argument of the macro call.
struct RemoveUnnecessaryPrintlnArgument {
    element: PsiNode<RsMacroCall>,
}

impl RsQuickFixBase for RemoveUnnecessaryPrintlnArgument {
    type Element = PsiNode<RsMacroCall>;

    fn element(&self) -> &PsiNode<RsMacroCall> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.unnecessary.argument", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMacroCall>) {
        let db = ctx.db;
        let Some(format_macro_arg) = element
            .try_syntax_node(db)
            .and_then(|call| call.format_macro_argument())
            .map(PsiNode::new)
        else {
            return;
        };
        let Some(arg) = empty_string_arg(db, &format_macro_arg) else {
            return;
        };
        let Some(parent) = arg.syntax(db).parent() else {
            return;
        };
        let mut editor = SyntaxEditor::new(parent);
        editor.delete(arg.syntax(db));
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove the unnecessary argument: {error}");
        }
    }
}

/// The only argument of the format macro call if it is an empty string literal.
fn empty_string_arg(
    db: &RoverDb,
    arg: &PsiNode<RsFormatMacroArgument>,
) -> Option<PsiNode<RsFormatMacroArg>> {
    let mut args = arg.syntax_node(db).format_macro_arg_list();
    let single_arg = args.next().filter(|_| args.next().is_none())?;
    (single_arg.syntax().text() == "\"\"").then(|| PsiNode::new(single_arg))
}
