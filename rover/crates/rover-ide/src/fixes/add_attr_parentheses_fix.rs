//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddAttrParenthesesFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsMetaItem;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces an attribute `attr` with `attr()` and puts the caret between the parentheses.
#[derive(Debug, Clone)]
pub struct AddAttrParenthesesFix {
    element: PsiNode<RsMetaItem>,
    attr_name: String,
}

impl AddAttrParenthesesFix {
    pub fn new(element: PsiNode<RsMetaItem>, attr_name: String) -> AddAttrParenthesesFix {
        AddAttrParenthesesFix { element, attr_name }
    }
}

impl RsQuickFixBase for AddAttrParenthesesFix {
    type Element = PsiNode<RsMetaItem>;

    fn element(&self) -> &PsiNode<RsMetaItem> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.parentheses", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.parentheses.to", &[&self.attr_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMetaItem>) {
        todo!()
    }
}
