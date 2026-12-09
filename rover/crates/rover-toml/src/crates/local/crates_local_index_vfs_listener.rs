//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CratesLocalIndexVfsListener.kt

use std::sync::{Arc, Weak};

use rover_base::vfs::VfsEvent;
use rover_db::RoverDb;

use super::crates_local_index_service::CratesLocalIndexService;
use super::crates_local_index_service_impl::CratesLocalIndexServiceImpl;

/// Updates the crates local index when the refs of the cargo registry index change.
#[derive(Debug, Clone)]
pub struct CratesLocalIndexVfsListener {
    db: Weak<RoverDb>,
}

impl CratesLocalIndexVfsListener {
    pub fn new(db: &Arc<RoverDb>) -> CratesLocalIndexVfsListener {
        CratesLocalIndexVfsListener {
            db: Arc::downgrade(db),
        }
    }

    /// Returns the action to run after `events` are applied, if they are relevant.
    pub fn prepare_change(&self, events: &[VfsEvent]) -> Option<Box<dyn FnOnce() + Send>> {
        let db = self.db.upgrade()?;
        let service = <dyn CratesLocalIndexService>::get_instance_if_created(&db)?;
        let service = service
            .into_any()
            .downcast::<CratesLocalIndexServiceImpl>()
            .ok()?;

        if !service.has_interesting_event(events) {
            return None;
        }

        Some(Box::new(move || service.update_index()))
    }
}
