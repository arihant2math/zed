//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/UnitTestRustcCacheService.kt

use std::any::Any;
use std::sync::{Arc, LazyLock};

use parking_lot::RwLock;

use crate::toolchain::impl_::RustcVersion;

pub type CachedRustcValue = Arc<dyn Any + Send + Sync>;

/// This cache is used *only* in unit tests.
///
/// We assume that `sysroot`, the list of targets, `--print cfg` and the stdlib are not changed
/// (in unit tests) until the version of rustc is changed, so these values can be cached for all
/// tests. The cache significantly speeds up heavy tests with a full toolchain.
pub trait UnitTestRustcCacheService: Send + Sync {
    /// Computes the value of `computation`, identified by `computation_key`, or returns a cached
    /// one.
    fn cached_inner(
        &self,
        rustc_version: Option<&RustcVersion>,
        computation_key: &'static str,
        cache_if: &mut dyn FnMut() -> bool,
        computation: &mut dyn FnMut() -> CachedRustcValue,
    ) -> CachedRustcValue;
}

impl dyn UnitTestRustcCacheService {
    /// Runs `computation` through the installed [`UnitTestRustcCacheService`]. Every closure
    /// type is cached separately.
    pub fn cached<T, F>(
        rustc_version: Option<&RustcVersion>,
        cache_if: impl FnOnce() -> bool,
        computation: F,
    ) -> Arc<T>
    where
        T: Send + Sync + 'static,
        F: FnOnce() -> T,
    {
        let service = SERVICE.read().clone();
        let mut cache_if = Some(cache_if);
        let mut computation = Some(computation);
        let value = service.cached_inner(
            rustc_version,
            std::any::type_name::<F>(),
            &mut || cache_if.take().is_some_and(|it| it()),
            &mut || {
                let computation = computation
                    .take()
                    .expect("invariant: a computation is run at most once");
                Arc::new(computation())
            },
        );
        value.downcast::<T>().unwrap_or_else(|_| {
            panic!(
                "cached value of {} has a wrong type",
                std::any::type_name::<F>()
            )
        })
    }

    /// Replaces the process-wide service, e.g. with a caching one in test binaries.
    pub fn install(service: Arc<dyn UnitTestRustcCacheService>) {
        *SERVICE.write() = service;
    }
}

static SERVICE: LazyLock<RwLock<Arc<dyn UnitTestRustcCacheService>>> =
    LazyLock::new(|| RwLock::new(Arc::new(UnitTestRustcCacheServiceImpl)));

/// The production implementation: never caches.
#[derive(Debug, Default)]
pub(crate) struct UnitTestRustcCacheServiceImpl;

impl UnitTestRustcCacheService for UnitTestRustcCacheServiceImpl {
    fn cached_inner(
        &self,
        _rustc_version: Option<&RustcVersion>,
        _computation_key: &'static str,
        _cache_if: &mut dyn FnMut() -> bool,
        computation: &mut dyn FnMut() -> CachedRustcValue,
    ) -> CachedRustcValue {
        computation()
    }
}
