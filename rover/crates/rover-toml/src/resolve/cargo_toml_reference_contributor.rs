//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlReferenceContributor.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::resolve::cargo_dependency_reference_provider::{
    CargoDependencyReferenceImpl, CargoDependencyReferenceProvider,
};
use crate::resolve::cargo_toml_dependency_features_reference_provider::{
    CargoTomlDependencyFeatureReference, CargoTomlDependencyFeaturesReferenceProvider,
};
use crate::resolve::cargo_toml_feature_dependency_reference_provider::{
    CargoTomlFeatureDependencyReference, CargoTomlFeatureDependencyReferenceProvider,
};
use crate::resolve::cargo_toml_file_reference_provider::{
    CargoTomlFileReference, CargoTomlFileReferenceProvider, PathPatternType,
};
use crate::resolve::cargo_toml_workspace_reference_provider::{
    CargoTomlWorkspaceReference, CargoTomlWorkspaceReferenceProvider,
};
use crate::toml::cargo_toml_psi_pattern::CargoTomlPsiPattern;
use crate::toml::util::{UtilFileIdExt, toml_plugin_is_abi_compatible};

/// Provides references for TOML elements in `Cargo.toml` files.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlReferenceContributor;

impl CargoTomlReferenceContributor {
    /// The references of `element` from the providers registered for the patterns matching it:
    /// dependency names, paths, feature dependencies, features of dependencies and items
    /// inherited from the workspace.
    pub fn get_references(db: &RoverDb, element: &SyntaxNode) -> Vec<CargoTomlReference> {
        let mut references = Vec::new();
        if !toml_plugin_is_abi_compatible() {
            return references;
        }
        let psi = SyntaxElement::Node(element.clone());
        let in_cargo_toml = element
            .file_id()
            .is_some_and(|file_id| file_id.is_cargo_toml(db));
        let workspace_key_references = if in_cargo_toml {
            CargoTomlWorkspaceReferenceProvider.get_workspace_key_references(element)
        } else {
            Vec::new()
        };
        if !workspace_key_references.is_empty() {
            references.extend(
                workspace_key_references
                    .into_iter()
                    .map(CargoTomlReference::Workspace),
            );
            return references;
        }
        if CargoTomlPsiPattern::on_dependency_key().accepts(db, &psi)
            || CargoTomlPsiPattern::on_specific_dependency_header_key().accepts(db, &psi)
        {
            references.extend(
                CargoDependencyReferenceProvider
                    .get_references_by_element(element)
                    .into_iter()
                    .map(CargoTomlReference::Dependency),
            );
        }
        for pattern_type in PathPatternType::VALUES {
            if pattern_type.pattern().accepts(db, &psi) {
                references.extend(
                    CargoTomlFileReferenceProvider::new(pattern_type)
                        .get_references_by_element(db, element)
                        .into_iter()
                        .map(CargoTomlReference::File),
                );
            }
        }
        if CargoTomlPsiPattern::on_feature_dependency_literal().accepts(db, &psi) {
            references.extend(
                CargoTomlFeatureDependencyReferenceProvider
                    .get_references_by_element(element)
                    .into_iter()
                    .map(CargoTomlReference::FeatureDependency),
            );
        }
        if CargoTomlPsiPattern::on_dependency_package_feature().accepts(db, &psi) {
            references.extend(
                CargoTomlDependencyFeaturesReferenceProvider
                    .get_references_by_element(element)
                    .into_iter()
                    .map(CargoTomlReference::DependencyFeature),
            );
        }
        if in_cargo_toml {
            references.extend(
                CargoTomlWorkspaceReferenceProvider
                    .get_inherited_name_references(element)
                    .into_iter()
                    .map(CargoTomlReference::Workspace),
            );
        }
        references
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
    Workspace(CargoTomlWorkspaceReference),
}

impl CargoTomlReference {
    pub fn range_in_element(&self) -> TextRange {
        match self {
            CargoTomlReference::Dependency(reference) => reference.range_in_element(),
            CargoTomlReference::File(reference) => reference.range_in_element,
            CargoTomlReference::FeatureDependency(reference) => reference.range_in_element(),
            CargoTomlReference::DependencyFeature(reference) => reference.range_in_element(),
            CargoTomlReference::Workspace(reference) => reference.range_in_element(),
        }
    }
}
