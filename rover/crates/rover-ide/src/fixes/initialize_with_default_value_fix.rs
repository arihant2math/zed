//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/InitializeWithDefaultValueFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::AnyRsElement;
use rover_db::RoverDb;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Initializes an uninitialized variable declared by `let x;` with a default value of its type
/// and lets the user edit it.
#[derive(Debug, Clone)]
pub struct InitializeWithDefaultValueFix {
    element: AnyRsElement,
}

impl InitializeWithDefaultValueFix {
    fn new(element: AnyRsElement) -> InitializeWithDefaultValueFix {
        InitializeWithDefaultValueFix { element }
    }

    /// The fix for a use of a variable, `element`, declared by a `let` with a single binding
    /// and no initializer.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &AnyRsElement,
    ) -> Option<InitializeWithDefaultValueFix> {
        todo!()
    }
}

impl RsQuickFixBase for InitializeWithDefaultValueFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.initialize.with.default.value", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        todo!()
    }
}
