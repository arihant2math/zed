//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/buildtool/CargoBuildContext.kt

use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use camino::Utf8PathBuf;
use dashmap::DashSet;
use parking_lot::{Condvar, Mutex};
use rover_base::cancel::CancellationToken;
use rover_base::notifications::{Notification, NotificationSeverity, NotificationSink};
use rover_base::stdext::CompletableFuture;
use rover_base::user_data::{Key, UserDataMap};
use rover_cargo::project::model::CargoProject;
use rover_cargo::toolchain::impl_::CompilerArtifactMessage;

use super::cargo_build_result::CargoBuildResult;

static BUILD_SEMAPHORE_KEY: Key<BuildSemaphore> = Key::new("BUILD_SEMAPHORE_KEY");

const BUILD_LOG_GROUP: &str = "Rust Build Log";

static NEXT_OBJECT_ID: AtomicU64 = AtomicU64::new(0);

/// The identifier of a build or of a build event. Builds are identified by a unique object,
/// build events by a name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BuildEventId {
    Object(u64),
    Text(String),
}

impl BuildEventId {
    /// A new identifier, different from all the previously created ones.
    pub fn new_object() -> BuildEventId {
        BuildEventId::Object(NEXT_OBJECT_ID.fetch_add(1, Ordering::Relaxed))
    }
}

impl From<String> for BuildEventId {
    fn from(text: String) -> BuildEventId {
        BuildEventId::Text(text)
    }
}

impl From<&str> for BuildEventId {
    fn from(text: &str) -> BuildEventId {
        BuildEventId::Text(text.to_owned())
    }
}

/// Reports the progress of a build, the equivalent of IntelliJ's `ProgressIndicator`.
pub trait BuildProgress: Send + Sync {
    fn cancellation_token(&self) -> CancellationToken;

    fn is_canceled(&self) -> bool {
        self.cancellation_token().is_cancelled()
    }

    fn push_state(&self);

    fn pop_state(&self);

    fn set_text(&self, text: &str);

    fn set_text2(&self, text: &str);

    fn set_indeterminate(&self, indeterminate: bool);

    fn set_fraction(&self, fraction: f64);
}

/// The process running a build.
pub trait BuildProcessHandler: Send + Sync {
    fn is_process_terminated(&self) -> bool;

    fn destroy_process(&self);
}

/// The environment a build is run in, the equivalent of IntelliJ's `ExecutionEnvironment`.
pub trait BuildEnvironment: Send + Sync {
    /// The artifacts of the successful build, used by the subsequent run of the executable.
    fn set_artifacts(&self, artifacts: Option<Vec<CompilerArtifactMessage>>);

    fn notify_process_not_started(&self);
}

/// Allows a single build at a time per project.
struct BuildSemaphore {
    permits: Mutex<usize>,
    released: Condvar,
}

impl BuildSemaphore {
    fn new(permits: usize) -> BuildSemaphore {
        BuildSemaphore {
            permits: Mutex::new(permits),
            released: Condvar::new(),
        }
    }

    fn try_acquire(&self, timeout: Duration) -> bool {
        let mut permits = self.permits.lock();
        if *permits == 0 {
            self.released.wait_for(&mut permits, timeout);
        }
        if *permits == 0 {
            return false;
        }
        *permits -= 1;
        true
    }

    fn release(&self) {
        *self.permits.lock() += 1;
        self.released.notify_one();
    }
}

pub(crate) fn current_time_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |it| it.as_millis() as i64)
}

pub struct CargoBuildContextBase {
    pub cargo_project: Arc<CargoProject>,
    pub progress_title: String,
    pub is_test_build: bool,
    pub build_id: BuildEventId,
    pub parent_id: BuildEventId,
    pub indicator: Mutex<Option<Arc<dyn BuildProgress>>>,
    pub errors: AtomicI32,
    pub error_codes: DashSet<String>,
    pub warnings: AtomicI32,
    pub artifacts: Mutex<Vec<CompilerArtifactMessage>>,
}

impl CargoBuildContextBase {
    pub fn new(
        cargo_project: Arc<CargoProject>,
        progress_title: String,
        is_test_build: bool,
        build_id: BuildEventId,
        parent_id: BuildEventId,
    ) -> CargoBuildContextBase {
        CargoBuildContextBase {
            cargo_project,
            progress_title,
            is_test_build,
            build_id,
            parent_id,
            indicator: Mutex::new(None),
            errors: AtomicI32::new(0),
            error_codes: DashSet::new(),
            warnings: AtomicI32::new(0),
            artifacts: Mutex::new(Vec::new()),
        }
    }

    pub fn working_directory(&self) -> Utf8PathBuf {
        self.cargo_project.working_directory().to_owned()
    }
}

pub struct CargoBuildContext {
    pub base: Arc<CargoBuildContextBase>,
    pub environment: Arc<dyn BuildEnvironment>,
    pub task_name: String,
    pub process_handler: Mutex<Option<Arc<dyn BuildProcessHandler>>>,
    pub result: CompletableFuture<CargoBuildResult>,
    /// Milliseconds since the Unix epoch.
    pub started: i64,
    /// Milliseconds since the Unix epoch.
    pub finished: AtomicI64,
    notifications: Arc<dyn NotificationSink>,
    build_semaphore: Arc<BuildSemaphore>,
}

impl CargoBuildContext {
    /// `project_data` is the user data of the whole project, which holds the semaphore shared
    /// by all the builds of the project.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cargo_project: Arc<CargoProject>,
        project_data: &UserDataMap,
        environment: Arc<dyn BuildEnvironment>,
        notifications: Arc<dyn NotificationSink>,
        task_name: String,
        progress_title: String,
        is_test_build: bool,
        build_id: BuildEventId,
        parent_id: BuildEventId,
    ) -> CargoBuildContext {
        let started = current_time_millis();
        CargoBuildContext {
            base: Arc::new(CargoBuildContextBase::new(
                cargo_project,
                progress_title,
                is_test_build,
                build_id,
                parent_id,
            )),
            environment,
            task_name,
            process_handler: Mutex::new(None),
            result: CompletableFuture::new(),
            started,
            finished: AtomicI64::new(started),
            notifications,
            build_semaphore: project_data
                .get_or_insert_with(&BUILD_SEMAPHORE_KEY, || BuildSemaphore::new(1)),
        }
    }

    fn duration(&self) -> i64 {
        self.finished.load(Ordering::Relaxed) - self.started
    }

    fn indicator(&self) -> Option<Arc<dyn BuildProgress>> {
        self.base.indicator.lock().clone()
    }

    /// Waits for the current build of the project to finish. Returns `false` and completes
    /// [`CargoBuildContext::result`] as canceled if the wait was canceled.
    pub fn wait_and_start(&self) -> bool {
        if let Some(indicator) = self.indicator() {
            indicator.push_state();
        }
        if let Some(indicator) = self.indicator() {
            indicator.set_text("Waiting for the current build to finish...");
            indicator.set_text2("");
        }
        let acquired = loop {
            if self.indicator().is_some_and(|it| it.is_canceled()) {
                break false;
            }
            if self.build_semaphore.try_acquire(Duration::from_millis(100)) {
                break true;
            }
        };
        if !acquired {
            self.canceled();
        }
        if let Some(indicator) = self.indicator() {
            indicator.pop_state();
        }
        acquired
    }

    pub fn finished(&self, is_success: bool) {
        let is_canceled = self.indicator().is_some_and(|it| it.is_canceled());

        let artifacts = (is_success && !is_canceled).then(|| self.base.artifacts.lock().clone());
        self.environment.set_artifacts(artifacts);

        self.finished
            .store(current_time_millis(), Ordering::Relaxed);
        self.build_semaphore.release();

        let errors = self.base.errors.load(Ordering::SeqCst);
        let warnings = self.base.warnings.load(Ordering::SeqCst);

        let finish_message;
        let finish_details;
        // We report successful builds with errors or warnings correspondingly
        let severity = if is_canceled {
            finish_message = format!("{} canceled", self.task_name);
            finish_details = None;
            NotificationSeverity::Information
        } else {
            let has_warnings_or_errors = errors > 0 || warnings > 0;
            finish_message = if is_success {
                format!("{} finished", self.task_name)
            } else {
                format!("{} failed", self.task_name)
            };
            finish_details = has_warnings_or_errors.then(|| {
                let errors_string = if errors == 1 { "error" } else { "errors" };
                let warnings_string = if warnings == 1 { "warning" } else { "warnings" };
                format!("{errors} {errors_string} and {warnings} {warnings_string}")
            });

            if !is_success {
                NotificationSeverity::Error
            } else if has_warnings_or_errors {
                NotificationSeverity::Warning
            } else {
                NotificationSeverity::Information
            }
        };

        let duration = self.duration();
        self.result.complete(CargoBuildResult::new(
            is_success,
            is_canceled,
            self.started,
            duration,
            errors,
            warnings,
            finish_message.clone(),
        ));

        self.notifications.notify(Notification::new(
            BUILD_LOG_GROUP,
            build_notification_message(&finish_message, finish_details.as_deref(), duration),
            severity,
        ));
    }

    pub fn canceled(&self) {
        self.finished
            .store(current_time_millis(), Ordering::Relaxed);

        self.result.complete(CargoBuildResult::new(
            false,
            true,
            self.started,
            self.duration(),
            self.base.errors.load(Ordering::SeqCst),
            self.base.warnings.load(Ordering::SeqCst),
            format!("{} canceled", self.task_name),
        ));

        self.environment.notify_process_not_started();
    }
}

fn build_notification_message(message: &str, details: Option<&str>, time: i64) -> String {
    let mut content = message.to_owned();
    if let Some(details) = details {
        content.push_str(" with ");
        content.push_str(details);
    }
    if time > 0 {
        content.push_str(" in ");
        content.push_str(&format_duration(time));
    }
    content
}

const TIME_UNITS: [&str; 5] = ["ms", "s", "m", "h", "d"];
const TIME_MULTIPLIERS: [i64; 5] = [1, 1000, 60, 60, 24];

/// Formats a duration in milliseconds as a sum of time units, e.g. `2 m 3 s 456 ms`.
fn format_duration(duration: i64) -> String {
    let mut fragments: Vec<(i64, usize)> = Vec::new();
    let mut count = duration;
    let mut i = 1;
    while i < TIME_UNITS.len() && count > 0 {
        let multiplier = TIME_MULTIPLIERS[i];
        if count < multiplier {
            break;
        }
        let remainder = count % multiplier;
        count /= multiplier;
        if remainder != 0 || !fragments.is_empty() {
            fragments.insert(0, (remainder, i - 1));
        }
        i += 1;
    }
    fragments.insert(0, (count, i - 1));

    fragments
        .iter()
        .map(|&(value, unit)| format!("{value} {}", TIME_UNITS[unit]))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Deref for CargoBuildContext {
    type Target = CargoBuildContextBase;

    fn deref(&self) -> &CargoBuildContextBase {
        &self.base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(0), "0 ms");
        assert_eq!(format_duration(500), "500 ms");
        assert_eq!(format_duration(2000), "2 s");
        assert_eq!(format_duration(123_456), "2 m 3 s 456 ms");
        assert_eq!(format_duration(60_000), "1 m");
        assert_eq!(format_duration(3_600_001), "1 h 0 m 0 s 1 ms");
    }
}
