//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RenameFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::AnyRsNamedElement;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Renames an element, or the module a `mod` declaration declares, with the rename refactoring.
#[derive(Debug, Clone)]
pub struct RenameFix {
    element: AnyRsNamedElement,
    new_name: String,
    fix_name: String,
}

impl RenameFix {
    /// `fix_name` is the text of the fix, see [`RenameFix::default_fix_name`].
    pub fn new(element: AnyRsNamedElement, new_name: String, fix_name: String) -> RenameFix {
        RenameFix {
            element,
            new_name,
            fix_name,
        }
    }

    /// "Rename to `new_name`".
    pub fn default_fix_name(new_name: &str) -> String {
        RsBundle::message("intention.name.rename.to", &[&new_name])
    }

    pub fn new_name(&self) -> &str {
        &self.new_name
    }
}

impl RsQuickFixBase for RenameFix {
    type Element = AnyRsNamedElement;

    fn element(&self) -> &AnyRsNamedElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.rename.element", &[])
    }

    fn text(&self) -> String {
        self.fix_name.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsNamedElement) {
        todo!()
    }
}
