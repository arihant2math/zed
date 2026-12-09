//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/CargoEventService.kt

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use camino::{Utf8Path, Utf8PathBuf};
use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::project::model::CargoProject;

/// The plugin uses the `cargo metadata` command to retrieve the project structure from Cargo's
/// point of view, which may change the `Cargo.lock` file. At the same time, the plugin watches
/// `Cargo.lock` to update the project structure because Cargo takes its content into account.
/// As a result, the plugin may call `cargo metadata` twice in a row, and the second call is
/// always redundant.
///
/// This service keeps the timestamps of the previous `cargo metadata` invocation for each Cargo
/// project to decide whether changes in `Cargo.lock` should be skipped.
#[derive(Debug, Default)]
pub struct CargoEventService {
    metadata_call_timestamps: Mutex<FxHashMap<Utf8PathBuf, u64>>,
}

impl CargoEventService {
    pub fn new() -> CargoEventService {
        CargoEventService::default()
    }

    pub fn on_metadata_call(&self, project_directory: &Utf8Path) {
        self.metadata_call_timestamps
            .lock()
            .insert(project_directory.to_owned(), current_time_millis());
    }

    /// Returns and forgets the time of the last `cargo metadata` call in `project_directory`,
    /// in milliseconds since the Unix epoch.
    pub fn extract_timestamp(&self, project_directory: &Utf8Path) -> Option<u64> {
        self.metadata_call_timestamps
            .lock()
            .remove(project_directory)
    }

    /// Forgets the timestamps of projects that are gone.
    pub fn cargo_projects_updated(&self, projects: &[Arc<CargoProject>]) {
        let project_dirs: FxHashSet<&Utf8Path> =
            projects.iter().map(|it| it.working_directory()).collect();
        self.metadata_call_timestamps
            .lock()
            .retain(|dir, _| project_dirs.contains(dir.as_path()));
    }
}

pub(crate) fn current_time_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |it| u64::try_from(it.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::Vfs;

    use super::*;

    #[test]
    fn timestamps() {
        let service = CargoEventService::new();
        let dir = Utf8Path::new("/src/proj");
        assert_eq!(service.extract_timestamp(dir), None);

        let before = current_time_millis();
        service.on_metadata_call(dir);
        let timestamp = service.extract_timestamp(dir).unwrap();
        assert!(timestamp >= before);
        assert_eq!(service.extract_timestamp(dir), None);
    }

    #[test]
    fn retains_existing_projects() {
        let service = CargoEventService::new();
        service.on_metadata_call(Utf8Path::new("/a"));
        service.on_metadata_call(Utf8Path::new("/b"));
        let vfs = Arc::new(Vfs::new());
        let project = Arc::new(CargoProject::new("/a/Cargo.toml".into(), vfs));
        service.cargo_projects_updated(&[project]);
        assert!(service.extract_timestamp(Utf8Path::new("/a")).is_some());
        assert!(service.extract_timestamp(Utf8Path::new("/b")).is_none());
    }
}
