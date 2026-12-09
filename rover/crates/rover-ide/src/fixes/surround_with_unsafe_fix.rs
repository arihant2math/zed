//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/SurroundWithUnsafeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsExpr;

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
        todo!()
    }
}
