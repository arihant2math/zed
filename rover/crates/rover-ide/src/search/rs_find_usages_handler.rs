//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsFindUsagesHandler.kt

use rover_core::psi::element::AnyRsElement;
use rover_core::psi::ext::search_references_to_any;
use rover_core::resolve::ref_::RsReference;
use rover_db::{GlobalSearchScope, RoverDb};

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

    /// The element followed by its secondary elements.
    pub fn primary_and_secondary_elements(&self) -> Vec<AnyRsElement> {
        let mut elements = Vec::with_capacity(1 + self.secondary_elements.len());
        elements.push(self.psi_element.clone());
        elements.extend(self.secondary_elements.iter().cloned());
        elements
    }

    /// The references to the element and to its secondary elements in `scope` (in their use
    /// scopes if `None`). All elements are searched in one pass, so that a call of a trait
    /// method is resolved once, not once per impl.
    pub fn find_references(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<Box<dyn RsReference>> {
        search_references_to_any(db, &self.primary_and_secondary_elements(), scope)
    }
}
