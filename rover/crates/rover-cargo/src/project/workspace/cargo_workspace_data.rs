//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/workspace/CargoWorkspaceData.kt

use std::path::PathBuf;

use camino::Utf8PathBuf;
use indexmap::{IndexMap, IndexSet};
use rover_base::stdext::HashCode;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::cargo::CfgOptions;
use crate::toolchain::impl_::CargoMetadataRawDependency;

use super::{DepKind, DepKindInfo, Edition, PackageOrigin, TargetKind};

pub type PackageId = String;

/// The root directory of a package, see [`super::Package::root_directory`].
pub type PackageRoot = Utf8PathBuf;

/// A [cargo feature](https://doc.rust-lang.org/cargo/reference/features.html) name.
pub type FeatureName = String;

/// An entry of a feature's dependency list in `Cargo.toml`:
///
/// ```toml
/// [features]
/// foo = [ "bar", "baz/quux" ]
/// #        ^dep   ^dep in other package
/// ```
pub type FeatureDep = String;

/// A POD-style representation of a [`super::CargoWorkspace`], used as an intermediate
/// representation between `cargo metadata` JSON and the workspace object graph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CargoWorkspaceData {
    pub packages: Vec<CargoWorkspaceDataPackage>,
    /// Resolved dependencies with package IDs (instead of just names and versions).
    pub dependencies: FxHashMap<PackageId, IndexSet<CargoWorkspaceDataDependency>>,
    /// Dependencies as they are listed in the package `Cargo.toml`, without package resolution
    /// or any additional data.
    pub raw_dependencies: FxHashMap<PackageId, Vec<CargoMetadataRawDependency>>,
    pub workspace_root_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoWorkspaceDataPackage {
    pub id: PackageId,
    pub content_root_url: String,
    pub name: String,
    pub version: String,
    pub targets: Vec<CargoWorkspaceDataTarget>,
    pub source: Option<String>,
    pub origin: PackageOrigin,
    pub edition: Edition,
    /// All features available in this package (including optional dependencies).
    pub features: IndexMap<FeatureName, Vec<FeatureDep>>,
    /// Features enabled from Cargo's point of view.
    pub enabled_features: FxHashSet<FeatureName>,
    pub cfg_options: Option<CfgOptions>,
    pub env: FxHashMap<String, String>,
    pub out_dir_url: Option<String>,
    pub proc_macro_artifact: Option<ProcMacroArtifact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoWorkspaceDataTarget {
    pub crate_root_url: String,
    pub name: String,
    pub kind: TargetKind,
    pub edition: Edition,
    pub doctest: bool,
    pub required_features: Vec<FeatureName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoWorkspaceDataDependency {
    pub id: PackageId,
    pub name: Option<String>,
    pub dep_kinds: Vec<DepKindInfo>,
}

impl CargoWorkspaceDataDependency {
    /// A dependency with an unknown name and kind, as reported by old Cargo versions.
    pub fn new(id: PackageId) -> CargoWorkspaceDataDependency {
        CargoWorkspaceDataDependency {
            id,
            name: None,
            dep_kinds: vec![DepKindInfo::new(DepKind::Unclassified)],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProcMacroArtifact {
    pub path: PathBuf,
    pub hash: HashCode,
}
