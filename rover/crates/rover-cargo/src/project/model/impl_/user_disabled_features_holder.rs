//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/UserDisabledFeaturesHolder.kt

use std::sync::Arc;

use camino::Utf8PathBuf;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::project::model::CargoProject;

use super::UserDisabledFeatures;

/// Stores [`UserDisabledFeatures`] separately from the list of Cargo projects, so that they can
/// be persisted in a different place.
#[derive(Debug, Default)]
pub struct UserDisabledFeaturesHolder {
    loaded_user_disabled_features: Mutex<FxHashMap<Utf8PathBuf, UserDisabledFeatures>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UserDisabledFeaturesState {
    pub cargo_projects: Vec<CargoProjectFeaturesState>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CargoProjectFeaturesState {
    pub file: String,
    pub packages: Vec<PackageFeaturesState>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackageFeaturesState {
    pub file: String,
    pub features: Vec<String>,
}

impl UserDisabledFeaturesHolder {
    pub fn new() -> UserDisabledFeaturesHolder {
        UserDisabledFeaturesHolder::default()
    }

    /// Returns the features read by [`UserDisabledFeaturesHolder::load_state`] and forgets them.
    pub fn take_loaded_user_disabled_features(
        &self,
    ) -> FxHashMap<Utf8PathBuf, UserDisabledFeatures> {
        std::mem::take(&mut self.loaded_user_disabled_features.lock())
    }

    pub fn get_state(&self, cargo_projects: &[Arc<CargoProject>]) -> UserDisabledFeaturesState {
        let mut state = UserDisabledFeaturesState::default();
        for cargo_project in cargo_projects {
            let pkg_to_features = cargo_project.user_disabled_features();
            if pkg_to_features.is_empty() {
                continue;
            }
            let mut packages: Vec<PackageFeaturesState> = pkg_to_features
                .pkg_root_to_disabled_features()
                .iter()
                .filter(|(_, features)| !features.is_empty())
                .map(|(pkg, features)| {
                    let mut features: Vec<String> = features.iter().cloned().collect();
                    features.sort();
                    PackageFeaturesState {
                        file: system_independent_path(pkg.as_str()),
                        features,
                    }
                })
                .collect();
            packages.sort_by(|a, b| a.file.cmp(&b.file));
            state.cargo_projects.push(CargoProjectFeaturesState {
                file: system_independent_path(cargo_project.manifest().as_str()),
                packages,
            });
        }
        state
    }

    pub fn load_state(&self, state: UserDisabledFeaturesState) {
        let loaded = state
            .cargo_projects
            .into_iter()
            .map(|cargo_project| {
                let features = UserDisabledFeatures::of(
                    cargo_project
                        .packages
                        .into_iter()
                        .map(|pkg| {
                            (
                                Utf8PathBuf::from(pkg.file),
                                pkg.features.into_iter().collect(),
                            )
                        })
                        .collect(),
                );
                (Utf8PathBuf::from(cargo_project.file), features)
            })
            .collect();
        *self.loaded_user_disabled_features.lock() = loaded;
    }
}

pub(crate) fn system_independent_path(path: &str) -> String {
    path.replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::Vfs;
    use rustc_hash::FxHashSet;

    use super::*;

    #[test]
    fn state_round_trip() {
        let vfs = Arc::new(Vfs::new());
        let mut project = CargoProject::new("/ws/Cargo.toml".into(), vfs.clone());
        project.user_disabled_features = UserDisabledFeatures::of(FxHashMap::from_iter([
            (
                Utf8PathBuf::from("/ws/foo"),
                FxHashSet::from_iter(["b".to_owned(), "a".to_owned()]),
            ),
            (Utf8PathBuf::from("/ws/bar"), FxHashSet::default()),
        ]));
        let empty = CargoProject::new("/other/Cargo.toml".into(), vfs);

        let holder = UserDisabledFeaturesHolder::new();
        let state = holder.get_state(&[Arc::new(project), Arc::new(empty)]);
        assert_eq!(
            serde_json::to_value(&state).unwrap(),
            serde_json::json!({
                "cargoProjects": [{
                    "file": "/ws/Cargo.toml",
                    "packages": [{ "file": "/ws/foo", "features": ["a", "b"] }],
                }],
            })
        );

        holder.load_state(state);
        let loaded = holder.take_loaded_user_disabled_features();
        let features = &loaded[&Utf8PathBuf::from("/ws/Cargo.toml")];
        assert_eq!(
            features.pkg_root_to_disabled_features()[&Utf8PathBuf::from("/ws/foo")],
            FxHashSet::from_iter(["a".to_owned(), "b".to_owned()])
        );
        assert!(holder.take_loaded_user_disabled_features().is_empty());
    }
}
