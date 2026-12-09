//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/SurroundWithUnsafeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::generated::nodes::{RsExpr, RsExprStmt};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::apply_and_reformat;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Wraps an expression, or the statement it is the expression of, in an `unsafe` block.
#[derive(Debug, Clone)]
pub struct SurroundWithUnsafeFix {
    expr: PsiNode<RsExpr>,
}

impl SurroundWithUnsafeFix {
    pub fn new(expr: PsiNode<RsExpr>) -> SurroundWithUnsafeFix {
        SurroundWithUnsafeFix { expr }
    }
}

impl RsQuickFixBase for SurroundWithUnsafeFix {
    type Element = PsiNode<RsExpr>;

    fn element(&self) -> &PsiNode<RsExpr> {
        &self.expr
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.surround.with.unsafe.block", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExpr>) {
        let db = ctx.db;
        let target = element
            .ancestor_strict::<PsiNode<RsExprStmt>>(db)
            .map_or_else(|| element.syntax(db), |stmt| stmt.syntax(db));
        let unsafe_block_expr = RsPsiFactory::new().create_unsafe_block_expr_or_stmt(&target);
        let mut editor = SyntaxEditor::new(target.root());
        editor.replace(target, unsafe_block_expr);
        if let Err(error) = apply_and_reformat(ctx, editor) {
            tracing::error!("cannot surround with an unsafe block: {error}");
        }
    }
}
