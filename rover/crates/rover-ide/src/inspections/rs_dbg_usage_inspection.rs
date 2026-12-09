//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDbgUsageInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsElementExt, RsMacroCallExt, RsReferenceElement};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsMacroCall, RsMacroExpr};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;
use crate::utils::psi_modification_util::PsiModificationUtil;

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
        let Some(macro_call) = element
            .as_node()
            .and_then(|node| RsMacroExpr::cast(node.clone()))
            .and_then(|expr| expr.macro_call())
        else {
            return;
        };
        let macro_call = PsiNode::new(macro_call);
        if macro_call.macro_name(db) != "dbg" {
            return;
        }
        let resolved_macro = macro_call
            .path(db)
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.resolve(db));
        if let Some(resolved_macro) = resolved_macro
            && resolved_macro.containing_crate(db).origin() != PackageOrigin::Stdlib
        {
            return;
        }
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(macro_call.syntax(db))) {
            return;
        }
        let fix = RsRemoveDbgQuickFix {
            element: macro_call.clone(),
            is_on_the_fly: self.holder.is_on_the_fly(),
        };
        self.holder.register_problem(
            db,
            &macro_call,
            RsBundle::message("dbg.usage", &[]),
            vec![Box::new(fix)],
        );
    }
}

/// Replaces `dbg!(expr)` with `expr`, keeping the caret at the same place of the expression.
struct RsRemoveDbgQuickFix {
    element: PsiNode<RsMacroCall>,
    is_on_the_fly: bool,
}

impl RsQuickFixBase for RsRemoveDbgQuickFix {
    type Element = PsiNode<RsMacroCall>;

    fn element(&self) -> &PsiNode<RsMacroCall> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.remove.dbg", &[])
    }

    fn text(&self) -> String {
        RsQuickFixBase::family_name(self)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMacroCall>) {
        let db = ctx.db;
        let Some(call) = element.try_syntax(db).and_then(RsMacroCall::cast) else {
            return;
        };
        let Some(expr) = call
            .expr_macro_argument()
            .and_then(|argument| argument.expr())
        else {
            return;
        };
        let expr_start = expr.syntax().text_range().start();
        let caret = ctx.editor().map(|editor| editor.caret_offset());
        let mut cursor_offset_to_expr = caret.map(|caret| caret.saturating_sub(expr_start));

        let parent_kind = call
            .syntax()
            .parent()
            .and_then(|parent| parent.parent())
            .map(|parent| parent.kind());
        let is_operand = parent_kind == Some(SyntaxKind::BINARY_EXPR.raw())
            || parent_kind == Some(SyntaxKind::DOT_EXPR.raw());
        let new_expr = if matches!(expr, RsExpr::BinaryExpr(_)) && is_operand {
            if let Some(offset) = &mut cursor_offset_to_expr {
                *offset = *offset + TextSize::new(1);
            }
            let text = format!("({})", expr.syntax().text());
            match RsPsiFactory::new().try_create_expression(&text) {
                Some(new_expr) => new_expr,
                None => {
                    tracing::warn!("cannot create an expression from `{text}`");
                    return;
                }
            }
        } else {
            expr
        };

        let new_len = TextSize::of(&new_expr.syntax().text());
        let new_start = call.syntax().text_range().start();
        let mut editor = SyntaxEditor::new(call.syntax().clone());
        element.replace_with_expr(db, &mut editor, &PsiNode::new(new_expr));
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove `dbg!`: {error}");
            return;
        }
        if !self.is_on_the_fly {
            return;
        }
        let Some(offset) = cursor_offset_to_expr else {
            return;
        };
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot remove `dbg!`: {error}");
            return;
        }
        if let Some(editor) = ctx.editor() {
            editor.move_caret_to_offset(new_start + offset.min(new_len));
        }
    }
}
