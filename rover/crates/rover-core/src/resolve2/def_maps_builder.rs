//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/DefMapsBuilder.kt

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use dashmap::DashMap;
use rover_db::RoverDb;
use rustc_hash::FxHashMap;

use crate::crate_::CrateRef;
use crate::resolve2::crate_def_map::CrateDefMap;
use crate::resolve2::def_map_service::DefMapService;

/// Builds [`CrateDefMap`]s for `crates` in parallel using `pool` and with respect to the
/// dependency graph.
pub struct DefMapsBuilder<'a> {
    db: &'a RoverDb,
    def_map_service: &'a DefMapService,
    /// Should be topologically sorted.
    crates: &'a [CrateRef],
    pool: Option<&'a rayon::ThreadPool>,
    pool_for_macros: Option<&'a rayon::ThreadPool>,

    /// Values - the number of dependencies for which the [`CrateDefMap`] is not built yet.
    remaining_dependencies_counts: FxHashMap<CrateRef, AtomicUsize>,
    built_def_maps: DashMap<CrateRef, Arc<CrateDefMap>>,

    remaining_number_crates: AtomicUsize,

    /// Only for profiling.
    tasks_times: DashMap<CrateRef, Duration>,
}

impl<'a> DefMapsBuilder<'a> {
    pub fn new(
        db: &'a RoverDb,
        def_map_service: &'a DefMapService,
        crates: &'a [CrateRef],
        def_maps: FxHashMap<CrateRef, Arc<CrateDefMap>>,
        pool: Option<&'a rayon::ThreadPool>,
        pool_for_macros: Option<&'a rayon::ThreadPool>,
    ) -> DefMapsBuilder<'a> {
        todo!()
    }

    pub fn build(&self) {
        todo!()
    }

    fn build_async(&self) {
        todo!()
    }

    fn build_sync(&self) {
        todo!()
    }

    fn do_build_sync(&self) {
        todo!()
    }

    fn build_def_map_async<'s>(&'s self, scope: &rayon::Scope<'s>, crate_: CrateRef) {
        todo!()
    }

    fn do_build_def_map(&self, crate_: &CrateRef) {
        todo!()
    }

    fn on_crate_finished<'s>(&'s self, scope: &rayon::Scope<'s>, crate_: &CrateRef) {
        todo!()
    }

    fn on_dependency_crate_finished<'s>(&'s self, scope: &rayon::Scope<'s>, crate_: CrateRef) {
        todo!()
    }

    fn print_time_statistics(&self, wall_time: Duration) {
        todo!()
    }
}

/// Needed because of `DefCollector::expand_macros_in_parallel`: def maps must be built on a
/// thread of `pool` so that nested parallel work runs on `pool` rather than on whatever pool the
/// current thread belongs to. See also `ResolveCommonThreadPool`.
fn invoke_without_helping_other_fork_join_pools(
    pool: &rayon::ThreadPool,
    action: impl FnOnce() + Send,
) {
    todo!()
}
