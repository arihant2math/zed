//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/TestUnitTestRustcCacheService.kt

use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::toolchain::impl_::RustcVersion;

use super::unit_test_rustc_cache_service::{CachedRustcValue, UnitTestRustcCacheService};

/// Caches every computation per rustc version, for test binaries running many tests against
/// the same toolchain.
#[derive(Default)]
pub struct TestUnitTestRustcCacheService {
    cache: Mutex<FxHashMap<(RustcVersion, &'static str), CachedRustcValue>>,
}

impl UnitTestRustcCacheService for TestUnitTestRustcCacheService {
    fn cached_inner(
        &self,
        rustc_version: Option<&RustcVersion>,
        computation_key: &'static str,
        cache_if: &mut dyn FnMut() -> bool,
        computation: &mut dyn FnMut() -> CachedRustcValue,
    ) -> CachedRustcValue {
        let Some(rustc_version) = rustc_version else {
            return computation();
        };
        if !cache_if() {
            return computation();
        }
        let key = (rustc_version.clone(), computation_key);
        if let Some(value) = self.cache.lock().get(&key) {
            return value.clone();
        }
        // Don't hold the lock while running the (slow) computation
        let value = computation();
        self.cache.lock().entry(key).or_insert(value).clone()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use semver::Version;

    use super::*;
    use crate::toolchain::impl_::RustChannel;
    use crate::util::UnitTestRustcCacheServiceImpl;

    fn compute(
        service: &dyn UnitTestRustcCacheService,
        version: Option<&RustcVersion>,
        key: &'static str,
        cache: bool,
        calls: &Cell<u32>,
    ) -> u32 {
        let value = service.cached_inner(version, key, &mut || cache, &mut || {
            calls.set(calls.get() + 1);
            Arc::new(calls.get())
        });
        *value.downcast::<u32>().unwrap()
    }

    #[test]
    fn caches_per_version_and_computation() {
        let service = TestUnitTestRustcCacheService::default();
        let v1 = RustcVersion::new(Version::new(1, 70, 0), "x86_64", RustChannel::Stable);
        let v2 = RustcVersion::new(Version::new(1, 71, 0), "x86_64", RustChannel::Stable);
        let calls = Cell::new(0);

        assert_eq!(compute(&service, Some(&v1), "a", true, &calls), 1);
        assert_eq!(compute(&service, Some(&v1), "a", true, &calls), 1);
        assert_eq!(compute(&service, Some(&v1), "b", true, &calls), 2);
        assert_eq!(compute(&service, Some(&v2), "a", true, &calls), 3);
        assert_eq!(compute(&service, None, "a", true, &calls), 4);
        assert_eq!(compute(&service, Some(&v1), "a", false, &calls), 5);
        assert_eq!(compute(&service, Some(&v1), "a", true, &calls), 1);
    }

    #[test]
    fn production_service_never_caches() {
        let version = RustcVersion::new(Version::new(1, 70, 0), "x86_64", RustChannel::Stable);
        let calls = Cell::new(0);
        let service = UnitTestRustcCacheServiceImpl;
        assert_eq!(compute(&service, Some(&version), "a", true, &calls), 1);
        assert_eq!(compute(&service, Some(&version), "a", true, &calls), 2);

        let value = <dyn UnitTestRustcCacheService>::cached(Some(&version), || true, || 42);
        assert_eq!(*value, 42);
    }
}
