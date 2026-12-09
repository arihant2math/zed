//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/workspace/PackageFeature.kt

use std::fmt;
use std::ops::Not;

use rover_base::graph::PresentableNodeData;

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

impl Not for FeatureState {
    type Output = FeatureState;

    fn not(self) -> FeatureState {
        match self {
            FeatureState::Enabled => FeatureState::Disabled,
            FeatureState::Disabled => FeatureState::Enabled,
        }
    }
}
