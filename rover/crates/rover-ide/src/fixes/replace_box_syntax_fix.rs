//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReplaceBoxSyntaxFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsUnaryExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `box expr` with `Box::new(expr)`.
#[derive(Debug, Clone)]
pub struct ReplaceBoxSyntaxFix {
    element: PsiNode<RsUnaryExpr>,
}

impl ReplaceBoxSyntaxFix {
    pub fn new(element: PsiNode<RsUnaryExpr>) -> ReplaceBoxSyntaxFix {
        ReplaceBoxSyntaxFix { element }
    }
}

impl RsQuickFixBase for ReplaceBoxSyntaxFix {
    type Element = PsiNode<RsUnaryExpr>;

    fn element(&self) -> &PsiNode<RsUnaryExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.replace.box.with.box.new", &[])
    }

    fn text(&self) -> String {
        self.family_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsUnaryExpr>) {
        let db = ctx.db;
        let unary = element.syntax_node(db);
        if unary.box_().is_none() {
            return;
        }
        let Some(expr) = unary.expr() else {
            return;
        };
        let box_expr = RsPsiFactory::new().create_box(&expr.syntax().text());
        let mut editor = SyntaxEditor::new(element.syntax(db));
        editor.replace(unary.syntax().clone(), box_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace `box` syntax: {error}");
        }
    }
}
