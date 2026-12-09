//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CratesLocalIndexUpdater.kt

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use rover_base::bundle::RsTomlBundle;
use rover_base::cancel::{CancellationSource, CancellationToken};
use rover_base::task_queue::{RsBackgroundTaskQueue, RsTask};
use rover_cargo::cargo::CargoConstants;
use rover_cargo::toolchain::RsToolchainBase;
use rover_db::RoverDb;

const CRATES_IO_INDEX_LAST_UPDATE: &str = "CRATES_IO_INDEX_LAST_UPDATE";

const DEFAULT_UPDATE_INTERVAL_MIN: i32 = 60;
const MIN_UPDATE_INTERVAL_MIN: i32 = 1;

const UPDATE_INTERVAL_REGISTRY_KEY: &str = "org.rust.crates.local.index.update.interval";

const UPDATE_PROJECT_DIR_NAME: &str = "crate_index_update_project";

const UPDATE_PROJECT_FILES: [FileTemplate; 2] = [
    // Cargo.toml should contain an external dependency to force cargo to load the crates index.
    FileTemplate {
        path: CargoConstants::MANIFEST_FILE,
        text: "[package]
name = \"crate_index_update_project\"
version = \"0.1.0\"
edition = \"2021\"

# See more keys and their definitions at https://doc.rust-lang.org/cargo/reference/manifest.html

[dependencies]
serde = \"1.0\"",
    },
    FileTemplate {
        path: "src/lib.rs",
        text: "",
    },
];

/// Periodically makes cargo update the git index of crates.io, which
/// [`CratesLocalIndexServiceImpl`](super::CratesLocalIndexServiceImpl) reads.
pub struct CratesLocalIndexUpdater {
    this: Weak<CratesLocalIndexUpdater>,
    db: Weak<RoverDb>,
    queue: RsBackgroundTaskQueue,
    /// The pending scheduled update, cancelled to drop the request.
    alarm: Mutex<Option<CancellationSource>>,
    is_updating: AtomicBool,
}

impl CratesLocalIndexUpdater {
    pub fn new(db: &Arc<RoverDb>) -> Arc<CratesLocalIndexUpdater> {
        Arc::new_cyclic(|this| CratesLocalIndexUpdater {
            this: this.clone(),
            db: Arc::downgrade(db),
            queue: RsBackgroundTaskQueue::default(),
            alarm: Mutex::new(None),
            is_updating: AtomicBool::new(false),
        })
    }

    pub fn get_instance(db: &RoverDb) -> Arc<CratesLocalIndexUpdater> {
        db.service::<CratesLocalIndexUpdater>()
    }

    pub fn update_crates_io_git_index(&self) {
        todo!()
    }

    fn on_update_finished(&self) {
        todo!()
    }

    fn schedule_update(&self, delay_millis: i32) {
        todo!()
    }

    pub fn dispose(&self) {
        todo!()
    }

    /// If there isn't any open Rust project, nothing needs the index.
    fn has_open_rust_project(db: &RoverDb) -> bool {
        todo!()
    }

    fn update_interval_millis() -> i32 {
        todo!()
    }

    /// The time of the last successful update in milliseconds since the Unix epoch, `0` if
    /// there was none.
    fn last_update_millis() -> i64 {
        todo!()
    }

    fn set_last_update_millis(value: i64) {
        todo!()
    }

    /// Makes cargo update the crates.io git index; `disposable` cancels the update.
    pub fn update_crates_io_git_index_with_disposable(disposable: &CancellationToken) -> bool {
        todo!()
    }

    fn create_update_project_if_needed(project_path: &Path) -> bool {
        todo!()
    }
}

/// There is no direct cargo command to update the crates.io registry index, so this runs a
/// cheap command resolving dependencies, `cargo metadata`, forcing cargo to use the git
/// protocol to load the whole index.
fn trigger_crates_io_git_index_update(
    toolchain: &dyn RsToolchainBase,
    disposable: &CancellationToken,
    project_path: &Path,
) -> bool {
    todo!()
}

struct CratesIoGitIndexUpdateTask {
    updater: Arc<CratesLocalIndexUpdater>,
}

impl RsTask for CratesIoGitIndexUpdateTask {
    fn title(&self) -> String {
        RsTomlBundle::message("rust.update.crates.index.progress.title", &[])
    }

    fn run(&mut self, indicator: &CancellationToken) {
        todo!()
    }

    fn on_success(&mut self) {
        todo!()
    }

    fn on_finished(&mut self) {
        self.updater.on_update_finished();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileTemplate {
    path: &'static str,
    text: &'static str,
}
