//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/DefMapsBuilder.kt

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use dashmap::DashMap;
use rover_base::cancel::{
    CancellationToken, check_canceled_current, current_cancellation_token, with_cancellation_token,
};
use rover_base::experiments::FeatureOverrides;
use rover_db::RoverDb;
use rover_db::db::rayon_pool_threads;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::crate_::CrateRef;
use crate::resolve2::crate_def_map::{CrateDefMap, RESOLVE_LOG};
use crate::resolve2::def_map_service::DefMapService;
use crate::resolve2::facade_build_def_map::build_def_map;
use crate::resolve2::shared_def_maps::SharedDefMaps;

/// Builds [`CrateDefMap`]s for `crates` in parallel using `pool` and with respect to the
/// dependency graph. A pool with more than [`rayon_pool_threads`] threads is replaced by one
/// with that many threads, see [`capped_pool`].
///
/// The tasks running on `pool` observe the cancellation token of the thread that created the
/// builder, so a write cancelling the reader stops all of them and releases
/// `DefMapService::def_maps_build_lock` without waiting for the remaining crates.
pub struct DefMapsBuilder<'a> {
    db: &'a RoverDb,
    def_map_service: &'a DefMapService,
    /// Should be topologically sorted.
    crates: &'a [CrateRef],
    pool: Option<&'a rayon::ThreadPool>,
    pool_for_macros: Option<&'a rayon::ThreadPool>,
    cancellation_token: CancellationToken,

    /// Values - the number of dependencies for which the [`CrateDefMap`] is not built yet.
    remaining_dependencies_counts: FxHashMap<CrateRef, AtomicUsize>,
    built_def_maps: DashMap<CrateRef, Arc<CrateDefMap>>,

    remaining_number_crates: AtomicUsize,
    /// Set when a task panicked; no further tasks are scheduled afterwards.
    failed: AtomicBool,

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
        debug_assert!(!crates.is_empty());
        let crates_set: FxHashSet<&CrateRef> = crates.iter().collect();
        let remaining_dependencies_counts = crates
            .iter()
            .map(|crate_| {
                let remaining_dependencies = crate_
                    .dependencies()
                    .iter()
                    .filter(|dep| crates_set.contains(&dep.crate_))
                    .count();
                (crate_.clone(), AtomicUsize::new(remaining_dependencies))
            })
            .collect();
        DefMapsBuilder {
            db,
            def_map_service,
            crates,
            pool: pool.map(capped_pool),
            pool_for_macros: pool_for_macros.map(capped_pool),
            cancellation_token: current_cancellation_token(),
            remaining_dependencies_counts,
            built_def_maps: def_maps.into_iter().collect(),
            remaining_number_crates: AtomicUsize::new(crates.len()),
            failed: AtomicBool::new(false),
            tasks_times: DashMap::new(),
        }
    }

    pub fn build(&self) {
        let start = Instant::now();
        if self.pool.is_some() {
            self.build_async();
        } else {
            self.build_sync();
        }
        self.print_time_statistics(start.elapsed());
    }

    fn build_async(&self) {
        let Some(pool) = self.pool else {
            return;
        };
        let crates_without_dependencies: Vec<CrateRef> = self
            .remaining_dependencies_counts
            .iter()
            .filter(|(_, count)| count.load(Ordering::SeqCst) == 0)
            .map(|(crate_, _)| crate_.clone())
            .collect();
        let overrides = FeatureOverrides::current();
        // task scheduling must be after all `count == 0` checks
        pool.scope(|scope| {
            overrides.scope(|| {
                with_cancellation_token(self.cancellation_token.clone(), || {
                    for crate_ in crates_without_dependencies {
                        self.build_def_map_async(scope, crate_);
                    }
                })
            })
        });
    }

    fn build_sync(&self) {
        match self.pool_for_macros {
            None => self.do_build_sync(),
            Some(pool_for_macros) => {
                let overrides = FeatureOverrides::current();
                invoke_without_helping_other_fork_join_pools(pool_for_macros, || {
                    overrides.scope(|| {
                        with_cancellation_token(self.cancellation_token.clone(), || {
                            self.do_build_sync()
                        })
                    })
                });
            }
        }
    }

    fn do_build_sync(&self) {
        for crate_ in self.crates {
            let start = Instant::now();
            self.do_build_def_map(crate_);
            self.tasks_times.insert(crate_.clone(), start.elapsed());
        }
    }

    fn build_def_map_async<'s>(&'s self, scope: &rayon::Scope<'s>, crate_: CrateRef) {
        debug_assert!(self.pool.is_some());
        let overrides = FeatureOverrides::current();
        scope.spawn(move |scope| {
            overrides.scope(|| {
                with_cancellation_token(self.cancellation_token.clone(), || {
                    if self.failed.load(Ordering::SeqCst) {
                        return;
                    }
                    let result = catch_unwind(AssertUnwindSafe(|| {
                        debug_assert!(!self.tasks_times.contains_key(&crate_));
                        let start = Instant::now();
                        self.do_build_def_map(&crate_);
                        self.tasks_times.insert(crate_.clone(), start.elapsed());
                    }));
                    if let Err(payload) = result {
                        self.failed.store(true, Ordering::SeqCst);
                        resume_unwind(payload);
                    }
                    self.on_crate_finished(scope, &crate_);
                })
            })
        });
    }

    fn do_build_def_map(&self, crate_: &CrateRef) {
        check_canceled_current();
        let Some(crate_id) = crate_.id() else {
            return;
        };
        let all_dependencies_def_maps: FxHashMap<CrateRef, Arc<CrateDefMap>> = crate_
            .flat_dependencies()
            .iter()
            .filter_map(|dependency| {
                // it can be absent e.g. if the dependency has no id
                let dependency_def_map = self.built_def_maps.get(dependency)?.clone();
                Some((dependency.clone(), dependency_def_map))
            })
            .collect();
        // A crate seen for the first time may reuse the def map another database built
        let shared_def_maps = SharedDefMaps::get();
        let holder = self.def_map_service.get_def_map_holder(crate_id);
        let shared = holder
            .def_map()
            .is_none()
            .then(|| shared_def_maps.find(self.db, crate_, &all_dependencies_def_maps))
            .flatten();
        let def_map = shared.or_else(|| {
            let def_map = build_def_map(
                self.db,
                crate_,
                &all_dependencies_def_maps,
                self.pool_for_macros,
                true,
            );
            if let Some(def_map) = &def_map {
                shared_def_maps.insert(self.db, crate_, def_map);
            }
            def_map
        });
        self.def_map_service
            .set_def_map(self.db, crate_id, def_map.clone());
        if let Some(def_map) = def_map {
            self.built_def_maps.insert(crate_.clone(), def_map);
        }
    }

    fn on_crate_finished<'s>(&'s self, scope: &rayon::Scope<'s>, crate_: &CrateRef) {
        if self.failed.load(Ordering::SeqCst) {
            return;
        }
        for dependent in crate_.reverse_dependencies() {
            self.on_dependency_crate_finished(scope, dependent);
        }
        self.remaining_number_crates.fetch_sub(1, Ordering::SeqCst);
    }

    fn on_dependency_crate_finished<'s>(&'s self, scope: &rayon::Scope<'s>, crate_: CrateRef) {
        let Some(count) = self.remaining_dependencies_counts.get(&crate_) else {
            return;
        };
        if count.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.build_def_map_async(scope, crate_);
        }
    }

    fn print_time_statistics(&self, wall_time: Duration) {
        if !tracing::enabled!(target: RESOLVE_LOG, tracing::Level::DEBUG) {
            return;
        }
        debug_assert_eq!(self.tasks_times.len(), self.crates.len());
        let mut times: Vec<(CrateRef, Duration)> = self
            .tasks_times
            .iter()
            .map(|entry| (entry.key().clone(), *entry.value()))
            .collect();
        let total_time: Duration = times.iter().map(|(_, time)| *time).sum();
        times.sort_by(|(_, a), (_, b)| b.cmp(a));
        let top5_crates = times
            .iter()
            .take(5)
            .map(|(crate_, time)| format!("{crate_:?} {}ms", time.as_millis()))
            .collect::<Vec<_>>()
            .join(", ");
        if self.pool.is_some() {
            tracing::debug!(
                target: RESOLVE_LOG,
                "wallTime: {}, totalTime: {}, parallelism coefficient: {:.2}.    Top 5 crates: {}",
                wall_time.as_millis(),
                total_time.as_millis(),
                total_time.as_secs_f64() / wall_time.as_secs_f64(),
                top5_crates,
            );
        } else {
            tracing::debug!(
                target: RESOLVE_LOG,
                "wallTime: {}.    Top 5 crates: {}",
                wall_time.as_millis(),
                top5_crates,
            );
        }
    }
}

/// `pool`, unless it has more than [`rayon_pool_threads`] threads: then a pool with that many
/// threads. The idle workers of a large pool spin looking for work, which costs more than the
/// extra threads gain.
fn capped_pool(pool: &rayon::ThreadPool) -> &rayon::ThreadPool {
    static CAPPED_POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(rayon_pool_threads())
            .thread_name(|index| format!("rover-def-maps-{index}"))
            .build()
            .expect("failed to create the def maps thread pool")
    });
    if pool.current_num_threads() <= rayon_pool_threads() {
        pool
    } else {
        &CAPPED_POOL
    }
}

/// Needed because of `DefCollector::expand_macros_in_parallel`: def maps must be built on a
/// thread of `pool` so that nested parallel work runs on `pool` rather than on whatever pool the
/// current thread belongs to. See also `ResolveCommonThreadPool`.
fn invoke_without_helping_other_fork_join_pools(
    pool: &rayon::ThreadPool,
    action: impl FnOnce() + Send,
) {
    pool.install(action);
}
