//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RsAddLabelFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::ext::AnyRsLabelReferenceOwner;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Labels the enclosing `while` loop `'a` and makes a `break` or `continue` refer to it.
#[derive(Debug, Clone)]
pub struct RsAddLabelFix {
    element: AnyRsLabelReferenceOwner,
}

impl RsAddLabelFix {
    pub fn new(element: AnyRsLabelReferenceOwner) -> RsAddLabelFix {
        RsAddLabelFix { element }
    }
}

impl RsQuickFixBase for RsAddLabelFix {
    type Element = AnyRsLabelReferenceOwner;

    fn element(&self) -> &AnyRsLabelReferenceOwner {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.label", &[])
    }

    fn text(&self) -> String {
        self.family_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsLabelReferenceOwner) {
        todo!()
    }
}
