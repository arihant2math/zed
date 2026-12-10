//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/workspace/PackageFeature.kt

use std::fmt;
use std::ops::Not;

use rover_base::graph::PresentableNodeData;
use serde::{Deserialize, Serialize};

use super::{FeatureName, Package};

/// A [cargo feature](https://doc.rust-lang.org/cargo/reference/features.html) with `name` in
/// the package `pkg`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PackageFeature {
    pub pkg: Package,
    pub name: FeatureName,
}

impl PackageFeature {
    pub fn new(pkg: Package, name: impl Into<FeatureName>) -> PackageFeature {
        PackageFeature {
            pkg,
            name: name.into(),
        }
    }
}

impl PresentableNodeData for PackageFeature {
    fn text(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for PackageFeature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.pkg.name(), self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeatureState {
    Enabled,
    Disabled,
}

impl FeatureState {
    pub fn is_enabled(self) -> bool {
        match self {
            FeatureState::Enabled => true,
            FeatureState::Disabled => false,
        }
    }
}

/// The features of workspace packages that are enabled unless the user overrides them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureActivation {
    /// Like Cargo: the `default` feature, the features it enables, and the features requested
    /// by the dependency declarations of other workspace members.
    #[default]
    CargoDefault,
    /// Every feature.
    All,
}

/// Why a feature has its state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureSource {
    /// The user explicitly enabled or disabled the feature.
    User,
    /// The feature is enabled by [`FeatureActivation`]: it is the `default` feature, or every
    /// feature is enabled.
    Default,
    /// A dependency declaration of another package requests the feature.
    Dependency,
    /// The feature is enabled only because an enabled feature depends on it.
    Implied,
}

impl Not for FeatureState {
    type Output = FeatureState;

    fn not(self) -> FeatureState {
        match self {
            FeatureState::Enabled => FeatureState::Disabled,
            FeatureState::Disabled => FeatureState::Enabled,
        }
    }
}
