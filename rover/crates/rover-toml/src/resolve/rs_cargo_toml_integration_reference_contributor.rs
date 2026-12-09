//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/RsCargoTomlIntegrationReferenceContributor.kt

use rover_core::lang_core::rs_psi_pattern::RsPsiPattern;
use rover_db::RoverDb;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::resolve::rs_cfg_feature_reference_provider::{
    RsCfgFeatureReferenceProvider, RsCfgFeatureReferenceReference,
};
use crate::toml::util::toml_plugin_is_abi_compatible;

/// Provides references (that point to TOML elements) for Rust elements in Rust files.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCargoTomlIntegrationReferenceContributor;

impl RsCargoTomlIntegrationReferenceContributor {
    /// The references of `element` from the providers registered for the patterns matching it:
    /// the features of `cfg(feature = "...")`.
    pub fn get_references(
        _db: &RoverDb,
        element: &SyntaxNode,
    ) -> Vec<RsCfgFeatureReferenceReference> {
        if !toml_plugin_is_abi_compatible() {
            return Vec::new();
        }
        if RsPsiPattern::any_cfg_feature().accepts(&SyntaxElement::Node(element.clone())) {
            RsCfgFeatureReferenceProvider.get_references_by_element(element)
        } else {
            Vec::new()
        }
    }
}
