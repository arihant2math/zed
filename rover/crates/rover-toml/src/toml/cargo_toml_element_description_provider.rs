//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoTomlElementDescriptionProvider.kt

use rover_core::presentation::ElementDescriptionLocation;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::TomlKeySegment;

use crate::toml::util::{UtilTomlKeySegmentExt, toml_plugin_is_abi_compatible};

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
        if !toml_plugin_is_abi_compatible() {
            return None;
        }
        let segment = TomlKeySegment::cast(element.clone())?;
        if !segment.is_feature_def(db) {
            return (location == ElementDescriptionLocation::UsageViewType)
                .then(|| "Toml key".to_owned());
        }
        match location {
            ElementDescriptionLocation::UsageViewShortName => segment.name(),
            ElementDescriptionLocation::UsageViewNodeText
            | ElementDescriptionLocation::UsageViewLongName
            | ElementDescriptionLocation::HighlightUsages => Some(format!(
                "Cargo feature \"{}\"",
                segment.name().as_deref().unwrap_or("null")
            )),
            ElementDescriptionLocation::UsageViewType => Some("Cargo feature".to_owned()),
            _ => None,
        }
    }
}
