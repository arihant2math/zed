//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CratesLocalIndexUpdater.kt

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use camino::Utf8Path;
use indexmap::IndexMap;

use parking_lot::Mutex;
use rover_base::bundle::RsTomlBundle;
use rover_base::cancel::{CancellationSource, CancellationToken};
use rover_base::openapiext::{CommandLineExt, RsPathManager, RsProcessExecutionExceptionKind};
use rover_base::task_queue::{RsBackgroundTaskQueue, RsTask};
use rover_cargo::cargo::CargoConstants;
use rover_cargo::toolchain::tools::Cargo;
use rover_cargo::toolchain::{BacktraceMode, EnvironmentVariablesData, RsToolchainBase};
use rover_db::RoverDb;

use super::{CratesLocalIndexService, CratesLocalIndexServiceImpl};

const CRATES_IO_INDEX_LAST_UPDATE: &str = "CRATES_IO_INDEX_LAST_UPDATE";

const DEFAULT_UPDATE_INTERVAL_MIN: i32 = 60;
const MIN_UPDATE_INTERVAL_MIN: i32 = 1;

const UPDATE_INTERVAL_REGISTRY_KEY: &str = "org.rust.crates.local.index.update.interval";

const ALARM_POLL_INTERVAL: Duration = Duration::from_millis(100);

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
        if self.is_updating.load(Ordering::Acquire) {
            return;
        }
        let (Some(db), Some(updater)) = (self.db.upgrade(), self.this.upgrade()) else {
            return;
        };
        // If there isn't any open project with Rust, we don't need to update anything
        // because there isn't a client for the corresponding data.
        // When the next project with Rust is opened,
        // its project model update will trigger `CratesLocalIndexWaker`
        // which invokes `update_crates_io_git_index` again.
        if !Self::has_open_rust_project(&db) {
            return;
        }

        let since_last_update = now_millis() - Self::last_update_millis();
        let update_interval = Self::update_interval_millis();

        if since_last_update < i64::from(update_interval) {
            if self.alarm.lock().is_none() {
                self.schedule_update(update_interval.wrapping_sub(since_last_update as i32));
            }
            return;
        }
        if self
            .is_updating
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        if let Some(alarm) = self.alarm.lock().take() {
            alarm.cancel();
        }

        self.queue
            .run(Box::new(CratesIoGitIndexUpdateTask { updater }));
    }

    fn on_update_finished(&self) {
        tracing::info!("crates.io index update finished");
        self.is_updating.store(false, Ordering::Release);
        self.schedule_update(Self::update_interval_millis());
    }

    fn schedule_update(&self, delay_millis: i32) {
        let mut alarm = self.alarm.lock();
        if alarm.is_some() {
            return;
        }
        let source = CancellationSource::new();
        let token = source.token();
        let updater = self.this.clone();
        let delay = Duration::from_millis(u64::try_from(delay_millis).unwrap_or(0));
        let spawned = thread::Builder::new()
            .name("CratesLocalIndexUpdater alarm".to_owned())
            .spawn(move || {
                let mut remaining = delay;
                while !remaining.is_zero() {
                    if token.is_cancelled() {
                        return;
                    }
                    let step = remaining.min(ALARM_POLL_INTERVAL);
                    thread::sleep(step);
                    remaining -= step;
                }
                let Some(updater) = updater.upgrade() else {
                    return;
                };
                {
                    let mut alarm = updater.alarm.lock();
                    if token.is_cancelled() {
                        return;
                    }
                    *alarm = None;
                }
                updater.update_crates_io_git_index();
            });
        match spawned {
            Ok(_) => {
                *alarm = Some(source);
                tracing::info!("crates.io index update is scheduled in {delay_millis} ms");
            }
            Err(error) => tracing::error!("Failed to schedule crates.io index update: {error}"),
        }
    }

    pub fn dispose(&self) {
        if let Some(alarm) = self.alarm.lock().take() {
            alarm.cancel();
        }
        self.queue.dispose();
    }

    /// If there isn't any open Rust project, nothing needs the index.
    fn has_open_rust_project(db: &RoverDb) -> bool {
        db.cargo_projects()
            .is_some_and(|projects| !projects.all_projects().is_empty())
    }

    fn update_interval_millis() -> i32 {
        let interval_min = i32::max(
            MIN_UPDATE_INTERVAL_MIN,
            registry_int_value(UPDATE_INTERVAL_REGISTRY_KEY, DEFAULT_UPDATE_INTERVAL_MIN),
        );
        let interval_millis = i64::from(interval_min) * 60 * 1000;
        i32::try_from(interval_millis).unwrap_or(i32::MAX)
    }

    /// The time of the last successful update in milliseconds since the Unix epoch, `0` if
    /// there was none.
    fn last_update_millis() -> i64 {
        last_update_file()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0)
    }

    fn set_last_update_millis(value: i64) {
        let Some(path) = last_update_file() else {
            return;
        };
        let result = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&path, value.to_string()));
        if let Err(error) = result {
            tracing::warn!("Failed to save the time of the crates.io index update: {error}");
        }
    }

    /// Makes cargo update the crates.io git index; `disposable` cancels the update.
    pub fn update_crates_io_git_index_with_disposable(disposable: &CancellationToken) -> bool {
        let Some(plugin_dir) = RsPathManager::plugin_dir_in_system() else {
            return false;
        };
        let project_path = plugin_dir.join(UPDATE_PROJECT_DIR_NAME);
        let project_created = Self::create_update_project_if_needed(&project_path);
        if !project_created {
            return false;
        }

        let Some(toolchain) = rover_cargo::toolchain::suggest() else {
            return false;
        };
        trigger_crates_io_git_index_update(&*toolchain, disposable, &project_path)
    }

    fn create_update_project_if_needed(project_path: &Path) -> bool {
        let create = || -> std::io::Result<()> {
            for FileTemplate { path, text } in UPDATE_PROJECT_FILES {
                let project_file_path = project_path.join(path);
                if !project_file_path.exists() {
                    if let Some(parent) = project_file_path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&project_file_path, text)?;
                }
            }
            Ok(())
        };
        match create() {
            Ok(()) => true,
            Err(error) => {
                tracing::error!(
                    "Failed to create update project at {}: {error}",
                    project_path.display()
                );
                false
            }
        }
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as i64)
}

fn last_update_file() -> Option<std::path::PathBuf> {
    Some(RsPathManager::plugin_dir_in_system()?.join(CRATES_IO_INDEX_LAST_UPDATE))
}

/// The registry key `key` is overridden by the environment variable with the same name
/// uppercased and with dots replaced by underscores.
fn registry_int_value(key: &str, default: i32) -> i32 {
    let variable = key.replace(['.', '-'], "_").to_uppercase();
    std::env::var(variable)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(default)
}

/// There is no direct cargo command to update the crates.io registry index, so this runs a
/// cheap command resolving dependencies, `cargo metadata`, forcing cargo to use the git
/// protocol to load the whole index.
fn trigger_crates_io_git_index_update(
    toolchain: &dyn RsToolchainBase,
    disposable: &CancellationToken,
    project_path: &Path,
) -> bool {
    let Some(project_path) = Utf8Path::from_path(project_path) else {
        tracing::error!(
            "Failed to update crates.io index: non-UTF-8 path {}",
            project_path.display()
        );
        return false;
    };
    let executable = toolchain.path_to_executable(Cargo::NAME);

    // Force cargo to use git protocol to load the whole crates.io index
    let envs = EnvironmentVariablesData::create(
        IndexMap::from([(
            "CARGO_REGISTRIES_CRATES_IO_PROTOCOL".to_owned(),
            "git".to_owned(),
        )]),
        true,
    );
    let parameters = ["metadata", "--format-version", "1"].map(str::to_owned);

    let mut command_line = toolchain.create_general_command_line(
        &executable,
        project_path,
        None,
        BacktraceMode::Full,
        &envs,
        &parameters,
        false,
        true,
    );
    match command_line.execute(disposable, None, None, None) {
        Ok(_) => true,
        Err(error) => {
            if matches!(error.kind, RsProcessExecutionExceptionKind::Canceled { .. }) {
                tracing::info!("Updating crates.io index was cancelled: {error}");
            } else {
                tracing::error!("Failed to update crates.io index: {error}");
            }
            false
        }
    }
}

struct CratesIoGitIndexUpdateTask {
    updater: Arc<CratesLocalIndexUpdater>,
}

impl RsTask for CratesIoGitIndexUpdateTask {
    fn title(&self) -> String {
        RsTomlBundle::message("rust.update.crates.index.progress.title", &[])
    }

    fn run(&mut self, indicator: &CancellationToken) {
        tracing::info!("crates.io index update started");

        let is_successful =
            CratesLocalIndexUpdater::update_crates_io_git_index_with_disposable(indicator);
        if is_successful {
            CratesLocalIndexUpdater::set_last_update_millis(now_millis());
        }
    }

    fn on_success(&mut self) {
        let Some(db) = self.updater.db.upgrade() else {
            return;
        };
        let Ok(index) = <dyn CratesLocalIndexService>::get_instance(&db)
            .into_any()
            .downcast::<CratesLocalIndexServiceImpl>()
        else {
            return;
        };
        index.recover_if_needed();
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
