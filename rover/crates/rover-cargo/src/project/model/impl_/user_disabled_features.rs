//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/UserDisabledFeatures.kt

use std::sync::{Arc, LazyLock};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::project::workspace::{FeatureName, FeatureState, Package, PackageFeature, PackageRoot};

pub type DisabledFeaturesMap = FxHashMap<PackageRoot, FxHashSet<FeatureName>>;

/// Cargo features explicitly disabled or enabled by the user, by package root. Immutable and
/// cheap to clone; see [`MutableUserDisabledFeatures`] for modifications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDisabledFeatures {
    pkg_root_to_disabled_features: Arc<DisabledFeaturesMap>,
    pkg_root_to_enabled_features: Arc<DisabledFeaturesMap>,
}

impl Default for UserDisabledFeatures {
    fn default() -> UserDisabledFeatures {
        UserDisabledFeatures::empty()
    }
}

impl UserDisabledFeatures {
    pub fn empty() -> UserDisabledFeatures {
        static EMPTY: LazyLock<Arc<DisabledFeaturesMap>> = LazyLock::new(Arc::default);
        UserDisabledFeatures {
            pkg_root_to_disabled_features: EMPTY.clone(),
            pkg_root_to_enabled_features: EMPTY.clone(),
        }
    }

    pub fn of(pkg_root_to_disabled_features: DisabledFeaturesMap) -> UserDisabledFeatures {
        UserDisabledFeatures::with_enabled(pkg_root_to_disabled_features, FxHashMap::default())
    }

    pub fn with_enabled(
        pkg_root_to_disabled_features: DisabledFeaturesMap,
        pkg_root_to_enabled_features: DisabledFeaturesMap,
    ) -> UserDisabledFeatures {
        UserDisabledFeatures {
            pkg_root_to_disabled_features: Arc::new(pkg_root_to_disabled_features),
            pkg_root_to_enabled_features: Arc::new(pkg_root_to_enabled_features),
        }
    }

    pub fn pkg_root_to_disabled_features(&self) -> &DisabledFeaturesMap {
        &self.pkg_root_to_disabled_features
    }

    pub fn pkg_root_to_enabled_features(&self) -> &DisabledFeaturesMap {
        &self.pkg_root_to_enabled_features
    }

    pub fn get_disabled_features<'a>(
        &self,
        packages: impl IntoIterator<Item = &'a Package>,
    ) -> Vec<PackageFeature> {
        features_of(&self.pkg_root_to_disabled_features, packages)
    }

    pub fn get_enabled_features<'a>(
        &self,
        packages: impl IntoIterator<Item = &'a Package>,
    ) -> Vec<PackageFeature> {
        features_of(&self.pkg_root_to_enabled_features, packages)
    }

    pub fn is_empty(&self) -> bool {
        is_empty(&self.pkg_root_to_disabled_features)
            && is_empty(&self.pkg_root_to_enabled_features)
    }

    pub fn to_mutable(&self) -> MutableUserDisabledFeatures {
        MutableUserDisabledFeatures {
            pkg_root_to_disabled_features: (*self.pkg_root_to_disabled_features).clone(),
            pkg_root_to_enabled_features: (*self.pkg_root_to_enabled_features).clone(),
        }
    }

    /// Keeps only the overridden features that exist in `packages`.
    pub fn retain<'a>(
        &self,
        packages: impl IntoIterator<Item = &'a Package>,
    ) -> UserDisabledFeatures {
        let packages: Vec<&Package> = packages.into_iter().collect();
        let mut new_map = UserDisabledFeatures::empty().to_mutable();
        for feature in self.get_disabled_features(packages.iter().copied()) {
            new_map.set_feature_state(&feature, FeatureState::Disabled);
        }
        for feature in self.get_enabled_features(packages.iter().copied()) {
            new_map.set_feature_state(&feature, FeatureState::Enabled);
        }
        new_map.into_immutable()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MutableUserDisabledFeatures {
    pub pkg_root_to_disabled_features: DisabledFeaturesMap,
    pub pkg_root_to_enabled_features: DisabledFeaturesMap,
}

impl MutableUserDisabledFeatures {
    pub fn get_disabled_features<'a>(
        &self,
        packages: impl IntoIterator<Item = &'a Package>,
    ) -> Vec<PackageFeature> {
        features_of(&self.pkg_root_to_disabled_features, packages)
    }

    pub fn get_enabled_features<'a>(
        &self,
        packages: impl IntoIterator<Item = &'a Package>,
    ) -> Vec<PackageFeature> {
        features_of(&self.pkg_root_to_enabled_features, packages)
    }

    pub fn is_empty(&self) -> bool {
        is_empty(&self.pkg_root_to_disabled_features)
            && is_empty(&self.pkg_root_to_enabled_features)
    }

    /// Records that the user explicitly set the state of `feature`.
    pub fn set_feature_state(&mut self, feature: &PackageFeature, state: FeatureState) {
        let package_root = feature.pkg.root_directory();
        let (add_to, remove_from) = match state {
            FeatureState::Enabled => (
                &mut self.pkg_root_to_enabled_features,
                &mut self.pkg_root_to_disabled_features,
            ),
            FeatureState::Disabled => (
                &mut self.pkg_root_to_disabled_features,
                &mut self.pkg_root_to_enabled_features,
            ),
        };
        if let Some(features) = remove_from.get_mut(&package_root) {
            features.remove(&feature.name);
        }
        add_to
            .entry(package_root)
            .or_default()
            .insert(feature.name.clone());
    }

    /// Forgets the user's choice for `feature`, so that it gets its default state.
    pub fn reset_feature_state(&mut self, feature: &PackageFeature) {
        let package_root = feature.pkg.root_directory();
        for map in [
            &mut self.pkg_root_to_disabled_features,
            &mut self.pkg_root_to_enabled_features,
        ] {
            if let Some(features) = map.get_mut(&package_root) {
                features.remove(&feature.name);
            }
        }
    }

    /// Forgets the user's choices for all features of the package at `package_root`.
    pub fn reset_package(&mut self, package_root: &PackageRoot) {
        self.pkg_root_to_disabled_features.remove(package_root);
        self.pkg_root_to_enabled_features.remove(package_root);
    }

    pub fn into_immutable(self) -> UserDisabledFeatures {
        UserDisabledFeatures::with_enabled(
            self.pkg_root_to_disabled_features,
            self.pkg_root_to_enabled_features,
        )
    }
}

fn features_of<'a>(
    pkg_root_to_features: &DisabledFeaturesMap,
    packages: impl IntoIterator<Item = &'a Package>,
) -> Vec<PackageFeature> {
    packages
        .into_iter()
        .flat_map(|pkg| {
            pkg_root_to_features
                .get(&pkg.root_directory())
                .into_iter()
                .flatten()
                .filter(|name| pkg.raw_features().contains_key(*name))
                .map(|name| PackageFeature::new(pkg.clone(), name.clone()))
        })
        .collect()
}

fn is_empty(pkg_root_to_features: &DisabledFeaturesMap) -> bool {
    pkg_root_to_features
        .values()
        .all(|features| features.is_empty())
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;

    use super::*;
    use crate::cargo::{CargoConfig, CfgOptions};
    use crate::project::workspace::cargo_workspace::tests::{lib, package};
    use crate::project::workspace::{CargoWorkspace, CargoWorkspaceData, PackageOrigin};

    fn workspace() -> CargoWorkspace {
        let data = CargoWorkspaceData {
            packages: vec![
                package(
                    "foo",
                    PackageOrigin::Workspace,
                    vec![lib("foo", "foo")],
                    &[("a", &[]), ("b", &["a"])],
                ),
                package(
                    "bar",
                    PackageOrigin::Dependency,
                    vec![lib("bar", "bar")],
                    &[("c", &[])],
                ),
            ],
            ..CargoWorkspaceData::default()
        };
        CargoWorkspace::deserialize(
            Utf8PathBuf::from("/foo/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        )
    }

    fn names(features: &[PackageFeature]) -> Vec<String> {
        let mut names: Vec<String> = features.iter().map(ToString::to_string).collect();
        names.sort();
        names
    }

    #[test]
    fn set_feature_state() {
        let workspace = workspace();
        let foo = workspace.find_package_by_name("foo", None).unwrap();
        let bar = workspace.find_package_by_name("bar", None).unwrap();
        let packages: Vec<Package> = workspace.packages().collect();

        let mut features = UserDisabledFeatures::empty().to_mutable();
        assert!(features.is_empty());
        features.set_feature_state(
            &PackageFeature::new(foo.clone(), "a"),
            FeatureState::Disabled,
        );
        features.set_feature_state(
            &PackageFeature::new(bar.clone(), "c"),
            FeatureState::Disabled,
        );
        features.set_feature_state(
            &PackageFeature::new(foo.clone(), "b"),
            FeatureState::Disabled,
        );
        assert_eq!(
            names(&features.get_disabled_features(&packages)),
            ["bar/c", "foo/a", "foo/b"]
        );

        features.set_feature_state(
            &PackageFeature::new(foo.clone(), "a"),
            FeatureState::Enabled,
        );
        features.reset_feature_state(&PackageFeature::new(bar.clone(), "c"));
        let features = features.into_immutable();
        assert!(!features.is_empty());
        assert_eq!(names(&features.get_disabled_features(&packages)), ["foo/b"]);
        assert_eq!(names(&features.get_enabled_features(&packages)), ["foo/a"]);

        let mut features = features.to_mutable();
        features.set_feature_state(
            &PackageFeature::new(bar.clone(), "c"),
            FeatureState::Enabled,
        );
        features.reset_package(&foo.root_directory());
        assert_eq!(names(&features.get_enabled_features(&packages)), ["bar/c"]);
        features.reset_feature_state(&PackageFeature::new(bar, "c"));
        assert!(features.is_empty());
        assert!(!features.pkg_root_to_enabled_features.is_empty());
    }

    #[test]
    fn retain_drops_unknown_features() {
        let workspace = workspace();
        let packages: Vec<Package> = workspace.packages().collect();
        let features = UserDisabledFeatures::of(FxHashMap::from_iter([
            (
                PackageRoot::from("/foo"),
                FxHashSet::from_iter(["a".to_owned(), "missing".to_owned()]),
            ),
            (
                PackageRoot::from("/unknown"),
                FxHashSet::from_iter(["x".to_owned()]),
            ),
        ]));

        let retained = features.retain(&packages);
        assert_eq!(
            retained.pkg_root_to_disabled_features(),
            &FxHashMap::from_iter([(
                PackageRoot::from("/foo"),
                FxHashSet::from_iter(["a".to_owned()])
            )])
        );
        assert!(UserDisabledFeatures::empty().retain(&packages).is_empty());
    }
}
