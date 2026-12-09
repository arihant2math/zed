//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddAssocTypeBindingsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::AnyRsElement;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds `Name = ()` bindings for the missing associated types of a trait reference or a path
/// type and lets the user edit the types.
#[derive(Debug, Clone)]
pub struct AddAssocTypeBindingsFix {
    element: AnyRsElement,
    missing_types: Vec<String>,
}

impl AddAssocTypeBindingsFix {
    pub fn new(element: AnyRsElement, missing_types: Vec<String>) -> AddAssocTypeBindingsFix {
        AddAssocTypeBindingsFix {
            element,
            missing_types,
        }
    }
}

impl RsQuickFixBase for AddAssocTypeBindingsFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.missing.associated.types", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        todo!()
    }
}
