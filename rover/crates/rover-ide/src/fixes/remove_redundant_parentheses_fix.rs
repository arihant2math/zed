//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveRedundantParenthesesFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsParenExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces a parenthesized expression with the expression.
#[derive(Debug, Clone)]
pub struct RemoveRedundantParenthesesFix {
    element: PsiNode<RsParenExpr>,
}

impl RemoveRedundantParenthesesFix {
    pub fn new(element: PsiNode<RsParenExpr>) -> RemoveRedundantParenthesesFix {
        RemoveRedundantParenthesesFix { element }
    }
}

impl RsQuickFixBase for RemoveRedundantParenthesesFix {
    type Element = PsiNode<RsParenExpr>;

    fn element(&self) -> &PsiNode<RsParenExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.parentheses.from.expression", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsParenExpr>) {
        todo!()
    }
}
