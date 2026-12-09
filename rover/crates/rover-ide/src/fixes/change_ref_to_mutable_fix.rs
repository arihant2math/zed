//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeRefToMutableFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsExprRsUnaryExprExt, UnaryOperator};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsUnaryExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Turns an immutable reference `&x` into a mutable one, `&mut x`.
#[derive(Debug, Clone)]
pub struct ChangeRefToMutableFix {
    expr: PsiNode<RsUnaryExpr>,
}

impl ChangeRefToMutableFix {
    pub fn new(expr: PsiNode<RsUnaryExpr>) -> ChangeRefToMutableFix {
        ChangeRefToMutableFix { expr }
    }
}

impl RsQuickFixBase for ChangeRefToMutableFix {
    type Element = PsiNode<RsUnaryExpr>;

    fn element(&self) -> &PsiNode<RsUnaryExpr> {
        &self.expr
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.change.reference.to.mutable", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsUnaryExpr>) {
        let db = ctx.db;
        if element.operator_type(db) != UnaryOperator::Ref {
            return;
        }
        let Some(inner_expr) = element.syntax_node(db).expr() else {
            return;
        };
        let inner_text = inner_expr.syntax().text().to_string();
        let Some(mutable_expr) =
            RsPsiFactory::new().try_create_expression(&format!("&mut {inner_text}"))
        else {
            return;
        };
        let old = element.syntax(db);
        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(old, mutable_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot change the reference to mutable: {error}");
        }
    }
}
