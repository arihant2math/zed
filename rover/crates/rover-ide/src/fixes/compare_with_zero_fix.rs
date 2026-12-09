//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/CompareWithZeroFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsCastExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces a cast of a number to `bool`, `x as bool`, with `x != 0`.
#[derive(Debug, Clone)]
pub struct CompareWithZeroFix {
    expr: PsiNode<RsCastExpr>,
}

impl CompareWithZeroFix {
    fn new(expr: PsiNode<RsCastExpr>) -> CompareWithZeroFix {
        CompareWithZeroFix { expr }
    }

    /// The fix for `expression` if the cast expression is a number.
    pub fn create_if_compatible(
        db: &RoverDb,
        expression: &PsiNode<RsCastExpr>,
    ) -> Option<CompareWithZeroFix> {
        todo!()
    }
}

impl RsQuickFixBase for CompareWithZeroFix {
    type Element = PsiNode<RsCastExpr>;

    fn element(&self) -> &PsiNode<RsCastExpr> {
        &self.expr
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.compare.with.zero", &[])
    }

    fn text(&self) -> String {
        self.family_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsCastExpr>) {
        todo!()
    }
}
