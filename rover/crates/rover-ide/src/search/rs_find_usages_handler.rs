//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsFindUsagesHandler.kt

use rover_core::psi::element::AnyRsElement;

/// Finds usages of an element, and of its secondary elements: the declarations in trait impls
/// of an associated item of a trait or the other way round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsFindUsagesHandler {
    psi_element: AnyRsElement,
    secondary_elements: Vec<AnyRsElement>,
}

impl RsFindUsagesHandler {
    pub fn new(
        psi_element: AnyRsElement,
        secondary_elements: Vec<AnyRsElement>,
    ) -> RsFindUsagesHandler {
        RsFindUsagesHandler {
            psi_element,
            secondary_elements,
        }
    }

    pub fn psi_element(&self) -> &AnyRsElement {
        &self.psi_element
    }

    pub fn secondary_elements(&self) -> &[AnyRsElement] {
        &self.secondary_elements
    }
}
