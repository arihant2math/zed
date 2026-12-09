//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveMetaItemFix.kt

use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::red::SyntaxElement;

use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a feature from a `feature` attribute, or the whole attribute if it is the only one.
#[derive(Debug, Clone)]
pub struct RemoveMetaItemFix {
    base: RemoveElementFix,
}

impl RemoveMetaItemFix {
    pub fn new(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> RemoveMetaItemFix {
        todo!()
    }
}

impl RsQuickFixBase for RemoveMetaItemFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        self.base.element()
    }

    fn family_name(&self) -> String {
        self.base.family_name()
    }

    fn text(&self) -> String {
        self.base.text()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        todo!()
    }
}
