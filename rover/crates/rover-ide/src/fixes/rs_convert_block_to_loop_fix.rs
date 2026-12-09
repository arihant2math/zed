//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RsConvertBlockToLoopFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsBlockExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Turns a labeled block into a labeled `loop`.
#[derive(Debug, Clone)]
pub struct RsConvertBlockToLoopFix {
    element: PsiNode<RsBlockExpr>,
}

impl RsConvertBlockToLoopFix {
    pub fn new(element: PsiNode<RsBlockExpr>) -> RsConvertBlockToLoopFix {
        RsConvertBlockToLoopFix { element }
    }
}

impl RsQuickFixBase for RsConvertBlockToLoopFix {
    type Element = PsiNode<RsBlockExpr>;

    fn element(&self) -> &PsiNode<RsBlockExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.convert.to.loop", &[])
    }

    fn text(&self) -> String {
        self.family_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsBlockExpr>) {
        todo!()
    }
}
