//! Reopening a workspace with the standard library takes the stubs of the library files and
//! the macro expansions of the library `CrateDefMap`s from the persistent caches written by the
//! first load.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;
use rover_base::openapiext::set_unit_test_mode;
use rover_core::macros::errors::MacroExpansionError;
use rover_core::macros::shared_cache::MacroExpansionSharedCache;
use rover_core::persistent_caches::{PersistentCacheKey, PersistentCaches};
use rover_core::resolve2::get_all_def_maps;
use rover_core::resolve2::shared_def_maps::SharedDefMaps;
use rover_db::RoverDb;
use rover_db::persistent::{LoadMetrics, PersistentCacheStats};
use rover_db::stubs::SharedStubCache;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::fixture::{RsTestBase, TestFixture};
use rover_test_harness::hooks::{HookResult, MacroExpansionScope, TestEngineHooks, expect_hook};
use rover_test_harness::stdlib_cache::prebuilt_stdlib;

use crate::engine::RoverEngine;

/// Distinguishes the crates of the loads of a test from the crates other tests of the process
/// share (see `SharedDefMaps`).
static TESTS: AtomicUsize = AtomicUsize::new(0);

/// The engine with the persistent caches in `dir` attached as soon as the fixture database is
/// created, before anything is parsed or expanded.
struct WithPersistentCaches {
    engine: RoverEngine,
    dir: PathBuf,
}

impl TestEngineHooks for WithPersistentCaches {
    fn on_project_created(&self, fixture: &TestFixture) {
        let db = fixture.db();
        // Not the stubs built by other tests of the process
        db.set_shared_stub_cache(Arc::new(SharedStubCache::new(usize::MAX)));
        let key = PersistentCacheKey::new("test toolchain", [&b"Cargo.lock"[..]]);
        PersistentCaches::attach(db, &self.dir, key);
        self.engine.on_project_created(fixture);
    }

    fn on_project_disposed(&self, fixture: &TestFixture) {
        self.engine.on_project_disposed(fixture);
    }

    fn set_macro_expansion_enabled(&self, db: &RoverDb, enabled: bool) -> HookResult<()> {
        self.engine.set_macro_expansion_enabled(db, enabled)
    }

    fn set_macro_expansion_scope(
        &self,
        db: &RoverDb,
        scope: MacroExpansionScope,
        cache_key: &str,
    ) -> HookResult<()> {
        self.engine.set_macro_expansion_scope(db, scope, cache_key)
    }

    fn update_macro_expansions(&self, db: &RoverDb) -> HookResult<()> {
        self.engine.update_macro_expansions(db)
    }
}

#[derive(Debug)]
struct Load {
    stubs: LoadMetrics,
    stub_cache: PersistentCacheStats,
    expansions: LoadMetrics,
    macro_cache: PersistentCacheStats,
    expansion_files: usize,
}

/// Opens a project with the standard library in a fresh database with the persistent caches
/// in `dir`, builds the `CrateDefMap`s of all crates and saves the caches. The `CrateDefMap`s
/// are not shared, so that the next load with the same `cfg` builds them again.
fn load_stdlib(dir: &Path, cfg: &str) -> Option<Load> {
    set_unit_test_mode(true);
    prebuilt_stdlib()?;
    let load = Mutex::new(None);
    let hooks = Arc::new(WithPersistentCaches {
        engine: RoverEngine::new(),
        dir: dir.to_owned(),
    });
    RsTestBase::new()
        .hooks(hooks)
        .descriptor(ProjectDescriptor::WithStdlib)
        .cfg_options(&[cfg])
        .run(|f| {
            let db = f.db();
            expect_hook(f.hooks().set_macro_expansion_scope(
                db,
                MacroExpansionScope::All,
                "persistent caches",
            ));
            let def_maps = get_all_def_maps(db);
            let expansion_files = def_maps
                .iter()
                .map(|it| it.expansion_name_to_macro_call.read().len())
                .sum();
            let caches = db
                .try_service::<PersistentCaches>()
                .expect("the caches are attached");
            caches.save().unwrap();
            for def_map in &def_maps {
                SharedDefMaps::get().remove(def_map);
            }
            *load.lock() = Some(Load {
                stubs: caches.stubs().metrics(),
                stub_cache: caches.stubs().cache().stats(),
                expansions: MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db)
                    .metrics(),
                macro_cache: caches.macros().stats(),
                expansion_files,
            });
        });
    load.into_inner()
}

#[test]
fn reopening_hits_persistent_stdlib_and_macro_caches() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = format!(
        "persistent_caches_test_{}",
        TESTS.fetch_add(1, Ordering::Relaxed)
    );
    let Some(cold) = load_stdlib(dir.path(), &cfg) else {
        eprintln!("SKIP: no standard library sources");
        return;
    };
    let warm = load_stdlib(dir.path(), &cfg).unwrap();
    eprintln!("cold: {cold:?}\nwarm: {warm:?}");

    assert!(cold.stubs.computed > 100, "{cold:?}");
    assert!(
        cold.expansions.computed > 1000 && cold.expansions.loaded == 0,
        "{cold:?}"
    );
    assert!(cold.expansion_files > 1000, "{cold:?}");

    // Nothing of the standard library is parsed again, and only the failed expansions, which
    // are not persisted, are expanded again
    assert_eq!(warm.stubs.computed, 0, "{warm:?}");
    assert_eq!(warm.stubs.loaded, cold.stubs.computed + cold.stubs.loaded);
    assert_eq!((warm.stub_cache.added, warm.stub_cache.misses), (0, 0));
    assert_eq!(warm.expansions.loaded as usize, cold.macro_cache.added);
    assert_eq!(warm.expansions.computed, warm.macro_cache.misses);
    assert_eq!(warm.macro_cache.added, 0, "{warm:?}");
    assert_eq!(warm.expansion_files, cold.expansion_files);

    // In a fraction of the cold-start time
    let fraction = |warm: &LoadMetrics, cold: &LoadMetrics| {
        (warm.loaded_time + warm.computed_time).as_secs_f64() / cold.computed_time.as_secs_f64()
    };
    let stubs = fraction(&warm.stubs, &cold.stubs);
    let expansions = fraction(&warm.expansions, &cold.expansions);
    assert!(stubs < 0.1, "stubs: {stubs:.3} of the cold-start time");
    assert!(
        expansions < 0.1,
        "macros: {expansions:.3} of the cold-start time"
    );
}
