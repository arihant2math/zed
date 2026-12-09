//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/EncloseExprInBracesFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces an expression with a block `{ expr }`.
#[derive(Debug, Clone)]
pub struct EncloseExprInBracesFix {
    element: PsiNode<RsExpr>,
}

impl EncloseExprInBracesFix {
    pub fn new(element: PsiNode<RsExpr>) -> EncloseExprInBracesFix {
        EncloseExprInBracesFix { element }
    }
}

impl RsQuickFixBase for EncloseExprInBracesFix {
    type Element = PsiNode<RsExpr>;

    fn element(&self) -> &PsiNode<RsExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.enclose.expression.in.braces", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExpr>) {
        todo!()
    }
}
