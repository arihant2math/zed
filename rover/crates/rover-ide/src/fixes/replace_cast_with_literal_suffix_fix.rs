//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReplaceCastWithLiteralSuffixFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsCastExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces a cast of a literal, `1 as u8`, with the suffixed literal `1u8`.
#[derive(Debug, Clone)]
pub struct ReplaceCastWithLiteralSuffixFix {
    element: PsiNode<RsCastExpr>,
    fix_text: String,
}

impl ReplaceCastWithLiteralSuffixFix {
    pub fn new(db: &RoverDb, element: PsiNode<RsCastExpr>) -> ReplaceCastWithLiteralSuffixFix {
        let fix_text = ReplaceCastWithLiteralSuffixFix::fix_text(db, &element);
        ReplaceCastWithLiteralSuffixFix { element, fix_text }
    }

    /// "Replace with `<expr><type>`".
    fn fix_text(db: &RoverDb, element: &PsiNode<RsCastExpr>) -> String {
        todo!()
    }
}

impl RsQuickFixBase for ReplaceCastWithLiteralSuffixFix {
    type Element = PsiNode<RsCastExpr>;

    fn element(&self) -> &PsiNode<RsCastExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.replace.cast.with.literal.suffix", &[])
    }

    fn text(&self) -> String {
        self.fix_text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsCastExpr>) {
        todo!()
    }
}
