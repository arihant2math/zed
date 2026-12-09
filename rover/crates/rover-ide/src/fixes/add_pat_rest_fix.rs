//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddPatRestFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds `..` at the end of a struct or tuple struct pattern.
#[derive(Debug, Clone)]
pub struct AddPatRestFix {
    element: PsiNode<RsNode>,
}

impl AddPatRestFix {
    pub fn new(element: PsiNode<RsNode>) -> AddPatRestFix {
        AddPatRestFix { element }
    }
}

impl RsQuickFixBase for AddPatRestFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        todo!()
    }
}
