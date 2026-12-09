//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlReferenceContributor.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxNode;

use crate::resolve::cargo_dependency_reference_provider::CargoDependencyReferenceImpl;
use crate::resolve::cargo_toml_dependency_features_reference_provider::CargoTomlDependencyFeatureReference;
use crate::resolve::cargo_toml_feature_dependency_reference_provider::CargoTomlFeatureDependencyReference;
use crate::resolve::cargo_toml_file_reference_provider::CargoTomlFileReference;

/// Provides references for TOML elements in `Cargo.toml` files.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlReferenceContributor;

impl CargoTomlReferenceContributor {
    /// The references of `element` from the providers registered for the patterns matching it:
    /// dependency names, paths, feature dependencies and features of dependencies.
    pub fn get_references(db: &RoverDb, element: &SyntaxNode) -> Vec<CargoTomlReference> {
        todo!()
    }
}

/// A reference contributed to an element of a `Cargo.toml` by
/// [`CargoTomlReferenceContributor`].
#[derive(Debug, Clone)]
pub enum CargoTomlReference {
    Dependency(CargoDependencyReferenceImpl),
    File(CargoTomlFileReference),
    FeatureDependency(CargoTomlFeatureDependencyReference),
    DependencyFeature(CargoTomlDependencyFeatureReference),
}

impl CargoTomlReference {
    pub fn range_in_element(&self) -> TextRange {
        match self {
            CargoTomlReference::Dependency(reference) => reference.range_in_element(),
            CargoTomlReference::File(reference) => reference.range_in_element,
            CargoTomlReference::FeatureDependency(reference) => reference.range_in_element(),
            CargoTomlReference::DependencyFeature(reference) => reference.range_in_element(),
        }
    }
}
