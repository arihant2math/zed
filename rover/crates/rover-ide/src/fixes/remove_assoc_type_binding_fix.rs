//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveAssocTypeBindingFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes an associated type binding, and the generic argument list if it becomes empty.
#[derive(Debug, Clone)]
pub struct RemoveAssocTypeBindingFix {
    binding: PsiNode<RsNode>,
}

impl RemoveAssocTypeBindingFix {
    pub fn new(binding: PsiNode<RsNode>) -> RemoveAssocTypeBindingFix {
        RemoveAssocTypeBindingFix { binding }
    }
}

impl RsQuickFixBase for RemoveAssocTypeBindingFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.binding
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.redundant.associated.type", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        todo!()
    }
}
