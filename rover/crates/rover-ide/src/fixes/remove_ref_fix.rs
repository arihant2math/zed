//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveRefFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsExprRsUnaryExprExt, UnaryOperator};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsUnaryExpr};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Converts a reference to the owned value by removing the leading `&` or `&mut` of `expr`.
#[derive(Debug, Clone)]
pub struct RemoveRefFix {
    expr: PsiNode<RsUnaryExpr>,
    text: String,
}

impl RemoveRefFix {
    /// The fix for `expr` if it is a `&` or `&mut` expression.
    pub fn create_if_compatible(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<RemoveRefFix> {
        let expr: PsiNode<RsUnaryExpr> = expr.cast()?;
        let text = match expr.operator_type(db) {
            UnaryOperator::Ref => RsBundle::message("intention.name.remove", &[&"&"]),
            UnaryOperator::RefMut => RsBundle::message("intention.name.remove", &[&"&mut"]),
            _ => return None,
        };
        Some(RemoveRefFix { expr, text })
    }
}

impl RsQuickFixBase for RemoveRefFix {
    type Element = PsiNode<RsUnaryExpr>;

    fn element(&self) -> &PsiNode<RsUnaryExpr> {
        &self.expr
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.reference", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsUnaryExpr>) {
        let unary = element.syntax_node(ctx.db);
        let Some(inner) = unary.expr() else {
            return;
        };
        let mut editor = SyntaxEditor::new(unary.syntax().clone());
        editor.replace(unary.syntax().clone(), inner.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove reference: {error}");
        }
    }
}
