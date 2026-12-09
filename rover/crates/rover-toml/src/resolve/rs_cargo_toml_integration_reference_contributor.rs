//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/RsCargoTomlIntegrationReferenceContributor.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxNode;

use crate::resolve::rs_cfg_feature_reference_provider::RsCfgFeatureReferenceReference;

/// Provides references (that point to TOML elements) for Rust elements in Rust files.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCargoTomlIntegrationReferenceContributor;

impl RsCargoTomlIntegrationReferenceContributor {
    /// The references of `element` from the providers registered for the patterns matching it:
    /// the features of `cfg(feature = "...")`.
    pub fn get_references(db: &RoverDb, element: &SyntaxNode) -> Vec<RsCfgFeatureReferenceReference> {
        todo!()
    }
}
