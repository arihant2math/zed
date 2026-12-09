//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeToFieldShorthandFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsStructLiteralField;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `foo: foo` in a struct literal with the shorthand `foo`.
#[derive(Debug, Clone)]
pub struct ChangeToFieldShorthandFix {
    element: PsiNode<RsStructLiteralField>,
}

impl ChangeToFieldShorthandFix {
    pub fn new(element: PsiNode<RsStructLiteralField>) -> ChangeToFieldShorthandFix {
        ChangeToFieldShorthandFix { element }
    }

    /// Deletes the colon and the expression of `field`.
    pub fn apply_shorthand_init(ctx: &mut ActionContext<'_>, field: &PsiNode<RsStructLiteralField>) {
        todo!()
    }
}

impl RsQuickFixBase for ChangeToFieldShorthandFix {
    type Element = PsiNode<RsStructLiteralField>;

    fn element(&self) -> &PsiNode<RsStructLiteralField> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.use.initialization.shorthand", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsStructLiteralField>) {
        ChangeToFieldShorthandFix::apply_shorthand_init(ctx, element);
    }
}
