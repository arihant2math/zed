//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/TestCratesLocalIndexServiceImpl.kt

use std::any::Any;
use std::sync::Arc;

use indexmap::IndexMap;
use parking_lot::RwLock;
use rover_db::RoverDb;

use super::crates_local_index_service::{CargoRegistryCrate, CratesLocalIndexService, Error};

#[derive(Debug, Default)]
pub struct TestCratesLocalIndexServiceImpl {
    test_crates: RwLock<IndexMap<String, CargoRegistryCrate>>,
}

impl TestCratesLocalIndexServiceImpl {
    pub fn new() -> TestCratesLocalIndexServiceImpl {
        TestCratesLocalIndexServiceImpl::default()
    }

    pub fn test_crates(&self) -> IndexMap<String, CargoRegistryCrate> {
        self.test_crates.read().clone()
    }

    pub fn set_test_crates(&self, value: IndexMap<String, CargoRegistryCrate>) {
        *self.test_crates.write() = value;
    }
}

impl CratesLocalIndexService for TestCratesLocalIndexServiceImpl {
    fn get_crate(&self, crate_name: &str) -> Result<Option<CargoRegistryCrate>, Error> {
        Ok(self.test_crates.read().get(crate_name).cloned())
    }

    fn get_all_crate_names(&self) -> Result<Vec<String>, Error> {
        Ok(self.test_crates.read().keys().cloned().collect())
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }
}

/// Runs `action` with the crates index of `db` replaced by `crates`. The index service of `db`
/// must be a [`TestCratesLocalIndexServiceImpl`].
pub fn with_mocked_crates(
    db: &RoverDb,
    crates: IndexMap<String, CargoRegistryCrate>,
    action: impl FnOnce(),
) {
    struct Restore {
        resolver: Arc<TestCratesLocalIndexServiceImpl>,
        org_crates: Option<IndexMap<String, CargoRegistryCrate>>,
    }

    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(org_crates) = self.org_crates.take() {
                self.resolver.set_test_crates(org_crates);
            }
        }
    }

    let resolver = <dyn CratesLocalIndexService>::get_instance(db)
        .into_any()
        .downcast::<TestCratesLocalIndexServiceImpl>()
        .unwrap_or_else(|_| panic!("the crates local index service is not a test service"));
    let org_crates = resolver.test_crates();
    let _restore = Restore {
        resolver: resolver.clone(),
        org_crates: Some(org_crates),
    };
    resolver.set_test_crates(crates);
    action();
}
