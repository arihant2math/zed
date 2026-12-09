//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FacadeBuildDefMap.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::crate_::{CratePersistentId, CrateRef, Dependency};
use crate::psi::rs_file::Attributes;
use crate::resolve2::crate_def_map::{CrateDefMap, ModData};
use crate::resolve2::def_collector::{Import, MacroCallInfoBase};

/// Returns `None` if `crate_` has no `id` or `root_mod`, or if the crate should not be indexed
/// (e.g. a test/bench non-workspace crate).
pub fn build_def_map(
    db: &RoverDb,
    crate_: &CrateRef,
    all_dependencies_def_maps: &FxHashMap<CrateRef, Arc<CrateDefMap>>,
    pool: Option<&rayon::ThreadPool>,
    is_normal_crate: bool,
) -> Option<Arc<CrateDefMap>> {
    todo!()
}

/// Context for `ModCollector` and `DefCollector`.
#[derive(Debug)]
pub struct CollectorContext {
    pub crate_: CrateRef,
    /// See `get_hanging_mod_info`.
    pub hanging_mod_data: Option<Arc<ModData>>,

    /// All imports (including the ones expanded from macros - filled in `DefCollector`).
    pub imports: Vec<Import>,

    /// All macro calls.
    pub macro_calls: Vec<MacroCallInfoBase>,
}

impl CollectorContext {
    pub fn new(crate_: CrateRef, hanging_mod_data: Option<Arc<ModData>>) -> CollectorContext {
        CollectorContext {
            crate_,
            hanging_mod_data,
            imports: Vec::new(),
            macro_calls: Vec::new(),
        }
    }

    pub fn is_hanging_mode(&self) -> bool {
        self.hanging_mod_data.is_some()
    }
}

fn build_def_map_containing_explicit_items(
    db: &RoverDb,
    context: &mut CollectorContext,
    all_dependencies_def_maps: &FxHashMap<CrateRef, Arc<CrateDefMap>>,
    is_normal_crate: bool,
) -> Option<CrateDefMap> {
    todo!()
}

struct DependenciesDefMaps {
    direct_dependencies: FxHashMap<SmolStr, Arc<CrateDefMap>>,
    all_dependencies: FxHashMap<CratePersistentId, Arc<CrateDefMap>>,
    initial_extern_prelude: FxHashMap<SmolStr, Arc<CrateDefMap>>,
}

fn get_dependencies_def_maps(
    crate_: &CrateRef,
    all_dependencies_def_maps: &FxHashMap<CrateRef, Arc<CrateDefMap>>,
    stdlib_attributes: Attributes,
) -> DependenciesDefMaps {
    todo!()
}

fn should_auto_inject_dependency(
    crate_: &CrateRef,
    dependency: &Dependency,
    stdlib_attributes: Attributes,
) -> bool {
    todo!()
}

/// Finds the prelude based on the edition and root module attributes such as `#[no_std]`. The
/// prelude of the current crate can be overwritten by `#[prelude_import]`. See also:
/// - <https://github.com/rust-lang/rust/blob/master/compiler/rustc_builtin_macros/src/standard_library_imports.rs>
/// - <https://github.com/rust-lang/rust/pull/82217>
fn inject_prelude(def_map: &CrateDefMap) {
    todo!()
}

/// Rust injects implicit `extern crate std` in every crate root module unless it is a
/// `#![no_std]` crate, in which case `extern crate core` is injected. However, if there is a
/// (unstable?) `#![no_core]` attribute, nothing is injected.
///
/// <https://doc.rust-lang.org/book/using-rust-without-the-standard-library.html>
/// The stdlib itself is `#![no_std]`, and the core is `#![no_core]`.
fn create_extern_crate_std_import(def_map: &CrateDefMap) -> Option<Import> {
    todo!()
}
