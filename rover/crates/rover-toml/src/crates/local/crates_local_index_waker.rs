//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CratesLocalIndexWaker.kt

use std::sync::{Arc, Weak};

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::is_feature_enabled;
use rover_cargo::project::model::{CargoEventListener, CargoProject, CargoProjectsService};
use rover_db::RoverDb;

use super::crates_local_index_service::CratesLocalIndexService;
use super::crates_local_index_service_impl::CratesLocalIndexServiceImpl;
use super::crates_local_index_updater::CratesLocalIndexUpdater;

/// Loads the crates local index and starts updating the crates.io index once there are Cargo
/// projects.
#[derive(Debug, Clone)]
pub struct CratesLocalIndexWaker {
    db: Weak<RoverDb>,
}

impl CratesLocalIndexWaker {
    pub fn new(db: &Arc<RoverDb>) -> CratesLocalIndexWaker {
        CratesLocalIndexWaker {
            db: Arc::downgrade(db),
        }
    }
}

impl CargoEventListener for CratesLocalIndexWaker {
    fn cargo_projects_updated(
        &self,
        _service: &dyn CargoProjectsService,
        projects: &[Arc<CargoProject>],
    ) {
        if projects.is_empty() {
            return;
        }
        let Some(db) = self.db.upgrade() else {
            return;
        };
        if !is_feature_enabled(RsExperiments::CRATES_LOCAL_INDEX) {
            return;
        }

        // The main job - load the service
        let index = <dyn CratesLocalIndexService>::get_instance(&db);

        if let Ok(index) = index.into_any().downcast::<CratesLocalIndexServiceImpl>() {
            index.recover_if_needed();
        }

        CratesLocalIndexUpdater::get_instance(&db).update_crates_io_git_index();
    }
}
