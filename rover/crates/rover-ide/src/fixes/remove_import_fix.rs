//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveImportFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode, RsNode};
use rover_syntax::generated::nodes::RsUseSpeck;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a use speck or a whole use item.
#[derive(Debug, Clone)]
pub struct RemoveImportFix {
    element: PsiNode<RsNode>,
}

impl RemoveImportFix {
    pub fn new(element: PsiNode<RsNode>) -> RemoveImportFix {
        RemoveImportFix { element }
    }
}

impl RsQuickFixBase for RemoveImportFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.unused.import", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        todo!()
    }
}

/// Deletes `element`, a use speck or a use item. A group left empty is deleted with its use
/// speck; a group left with a single speck loses its braces.
fn delete_use_speck_or_use_item(ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
    todo!()
}

/// Deletes `use_speck`, or its use item if it is the root speck.
pub fn delete_use_speck(ctx: &mut ActionContext<'_>, use_speck: &PsiNode<RsUseSpeck>) {
    todo!()
}
