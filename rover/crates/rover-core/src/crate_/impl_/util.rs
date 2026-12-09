//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/crate/impl/Util.kt

use std::sync::LazyLock;

use indexmap::IndexSet;
use rover_base::openapiext::Testmark;
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::workspace::{FeatureState, TargetKind};
use rustc_hash::FxHashMap;

use crate::crate_::{CrateRef, Dependency};

pub trait UtilExt {
    /// All crates reachable through these dependencies, topologically sorted.
    fn flatten_top_sorted_deps(&self) -> IndexSet<CrateRef>;
}

impl UtilExt for [Dependency] {
    fn flatten_top_sorted_deps(&self) -> IndexSet<CrateRef> {
        let mut flat_deps = IndexSet::new();
        for dep in self {
            for flat_dep in dep.crate_.flat_dependencies() {
                flat_deps.insert(flat_dep.clone());
            }
            flat_deps.insert(dep.crate_.clone());
        }
        flat_deps
    }
}

pub struct CrateGraphTestmarks;

impl CrateGraphTestmarks {
    pub const CYCLIC_DEV_DEPENDENCY: Testmark = Testmark::new("CyclicDevDependency");
}

/// The cfg options of crates that are not backed by a Cargo target.
pub(crate) static EMPTY_CFG_OPTIONS: LazyLock<CfgOptions> = LazyLock::new(CfgOptions::empty);

pub(crate) static EMPTY_FEATURES: LazyLock<FxHashMap<String, FeatureState>> =
    LazyLock::new(FxHashMap::default);

pub(crate) static EMPTY_ENV: LazyLock<FxHashMap<String, String>> =
    LazyLock::new(FxHashMap::default);

/// The kind of crates that are not backed by a Cargo target.
pub(crate) static TEST_TARGET_KIND: TargetKind = TargetKind::Test;
