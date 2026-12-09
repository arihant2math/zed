//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeRefToMutableFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsUnaryExpr;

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
        todo!()
    }
}
