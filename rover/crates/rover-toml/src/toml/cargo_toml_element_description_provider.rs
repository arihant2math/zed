//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoTomlElementDescriptionProvider.kt

use rover_core::presentation::ElementDescriptionLocation;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxNode;

/// Describes Cargo features and other TOML keys in usage views and usage highlighting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct CargoTomlElementDescriptionProvider;

impl CargoTomlElementDescriptionProvider {
    pub fn get_element_description(
        &self,
        db: &RoverDb,
        element: &SyntaxNode,
        location: ElementDescriptionLocation,
    ) -> Option<String> {
        todo!()
    }
}
