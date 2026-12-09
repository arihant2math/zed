//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/RsDescriptionProvider.kt

use rover_db::RoverDb;

use crate::psi::element::AnyRsElement;

/// The place an element description is requested for, IntelliJ's `ElementDescriptionLocation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementDescriptionLocation {
    UsageViewNodeText,
    UsageViewShortName,
    UsageViewLongName,
    HighlightUsages,
    UsageViewType,
    Refactoring { include_parent: bool },
    Other,
}

/// Describes Rust elements in usage views, usage highlighting and refactoring messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsDescriptionProvider;

impl RsDescriptionProvider {
    pub fn get_element_description(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        location: ElementDescriptionLocation,
    ) -> Option<String> {
        todo!()
    }

    fn default_description(&self, db: &RoverDb, element: &AnyRsElement) -> Option<String> {
        todo!()
    }

    fn refactoring_description(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        include_parent: bool,
    ) -> Option<String> {
        todo!()
    }
}
