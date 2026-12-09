//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/CargoCommandLineInspectionProjectConfigurator.kt

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use camino::Utf8PathBuf;
use parking_lot::{Condvar, Mutex};
use rover_base::bundle::RsBundle;
use rover_base::stdext::await_with_check_cancelled;
use rover_base::task_queue::RsProjectTaskQueueService;
use rover_cargo::cargo::CargoConstants;
use rover_cargo::project::model::impl_::{
    CARGO_DISABLE_PROJECT_REFRESH_ON_CREATION, CargoProjectsServiceImpl,
};
use rover_cargo::project::model::{
    CargoEventListener, CargoRefreshStatus, UpdateStatus, guess_and_setup_rust_project,
};
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_core::macros::macro_expansion_task_listener::MacroExpansionTaskFinished;
use rover_db::RoverDb;

/// Reports the progress of a command-line (batch) inspection run, IntelliJ's
/// `CommandLineInspectionProgressReporter`.
pub trait CommandLineInspectionProgressReporter: Send + Sync {
    fn report_message(&self, min_verbose_level: u32, message: &str);

    fn report_error(&self, message: &str);
}

/// The project a command-line inspection run is configured for, IntelliJ's
/// `CommandLineInspectionProjectConfigurator.ConfiguratorContext`.
pub struct ConfiguratorContext<'a> {
    /// The root directory of the inspected project.
    pub project_path: Utf8PathBuf,
    pub logger: &'a dyn CommandLineInspectionProgressReporter,
}

/// Prepares a Cargo project for a command-line inspection run: loads the Cargo project model
/// and waits until the macros are expanded.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoCommandLineInspectionProjectConfigurator;

impl CargoCommandLineInspectionProjectConfigurator {
    pub fn name(&self) -> &'static str {
        "cargo"
    }

    pub fn description(&self) -> String {
        RsBundle::message("cargo.commandline.description", &[])
    }

    pub fn is_applicable(&self, context: &ConfiguratorContext<'_>) -> bool {
        context
            .project_path
            .join(CargoConstants::MANIFEST_FILE)
            .exists()
    }

    /// Disables the automatic refresh of Cargo projects on project creation.
    pub fn configure_environment(&self, _context: &ConfiguratorContext<'_>) {
        // SAFETY: the environment is configured before any analysis thread is started.
        unsafe { std::env::set_var(CARGO_DISABLE_PROJECT_REFRESH_ON_CREATION, "true") };
    }

    /// Disables the automatic update of the project model on changes of the manifests.
    pub fn pre_configure_project(&self, db: &RoverDb, _context: &ConfiguratorContext<'_>) {
        if let Some(settings) = db.try_service::<RustProjectSettingsService>() {
            settings.modify(|it| it.auto_update_enabled = false);
        }
    }

    /// Sets up the Rust project, then waits until the Cargo project model is loaded, the
    /// macros are expanded and all background tasks are finished.
    pub fn configure_project(&self, db: &RoverDb, context: &ConfiguratorContext<'_>) {
        let logger = LoggerWrapper {
            inspection_progress_reporter: context.logger,
        };

        let refresh_started = Arc::new(Signal::new());
        let refresh_finished = Arc::new(Signal::new());
        let macro_expansion_finished = Arc::new(Signal::new());
        let Some(cargo_projects_service) = db.cargo_projects() else {
            logger.error("Cargo project model loading failed to start");
            return;
        };
        cargo_projects_service.subscribe(Arc::new(RefreshListener {
            refresh_started: refresh_started.clone(),
            refresh_finished: refresh_finished.clone(),
        }));
        let subscription = MacroExpansionTaskFinished::subscribe(db, {
            let macro_expansion_finished = macro_expansion_finished.clone();
            move || macro_expansion_finished.set(())
        });

        let result = db
            .try_service::<CargoProjectsServiceImpl>()
            .is_some_and(|service| guess_and_setup_rust_project(&service, true));
        if !result {
            if cargo_projects_service.has_at_least_one_valid_project() {
                cargo_projects_service.refresh_all_projects();
            } else {
                logger.error("Cargo project model loading failed to start");
                db.events().unsubscribe(subscription);
                return;
            }
        }

        refresh_started.wait();
        logger.info("Cargo project model loading...");
        let status = refresh_finished.wait();
        logger.info(&format!(
            "Cargo project model loading finished: {}",
            format!("{status:?}").to_uppercase()
        ));

        for cargo_project in cargo_projects_service.all_projects() {
            if let UpdateStatus::UpdateFailed(reason) = cargo_project.merged_status() {
                logger.error(&reason);
            }
        }

        logger.info("Expanding Rust macros...");
        macro_expansion_finished.wait();
        db.events().unsubscribe(subscription);

        if let Some(task_queue) = db.try_service::<RsProjectTaskQueueService>() {
            while !task_queue.is_empty() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        logger.info("Rust macro expansion has been finished");
    }
}

/// A value set at most once that can be awaited, IntelliJ's `CountDownLatch(1)`.
struct Signal<T> {
    value: Mutex<Option<T>>,
    condition: Condvar,
}

impl<T: Clone> Signal<T> {
    fn new() -> Signal<T> {
        Signal {
            value: Mutex::new(None),
            condition: Condvar::new(),
        }
    }

    fn set(&self, value: T) {
        self.value.lock().get_or_insert(value);
        self.condition.notify_all();
    }

    /// Waits until the value is set, checking the cancellation of the active token.
    fn wait(&self) -> T {
        let mut guard = self.value.lock();
        loop {
            if let Some(value) = &*guard {
                return value.clone();
            }
            await_with_check_cancelled(&self.condition, &mut guard);
        }
    }
}

struct RefreshListener {
    refresh_started: Arc<Signal<()>>,
    refresh_finished: Arc<Signal<CargoRefreshStatus>>,
}

impl CargoEventListener for RefreshListener {
    fn on_refresh_started(&self) {
        self.refresh_started.set(());
    }

    fn on_refresh_finished(&self, status: CargoRefreshStatus) {
        self.refresh_finished.set(status);
    }
}

/// Logs messages both to the log and to the progress reporter of the inspection run.
struct LoggerWrapper<'a> {
    inspection_progress_reporter: &'a dyn CommandLineInspectionProgressReporter,
}

impl LoggerWrapper<'_> {
    fn info(&self, message: &str) {
        tracing::info!("{message}");
        self.inspection_progress_reporter.report_message(1, message);
    }

    fn error(&self, message: &str) {
        tracing::error!("{message}");
        self.inspection_progress_reporter.report_error(message);
    }
}
