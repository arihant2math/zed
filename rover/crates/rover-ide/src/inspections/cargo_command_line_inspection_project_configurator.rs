//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/CargoCommandLineInspectionProjectConfigurator.kt

use camino::Utf8PathBuf;
use rover_base::bundle::RsBundle;
use rover_cargo::cargo::CargoConstants;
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
    pub fn configure_environment(&self, context: &ConfiguratorContext<'_>) {
        todo!()
    }

    /// Disables the automatic update of the project model on changes of the manifests.
    pub fn pre_configure_project(&self, db: &RoverDb, context: &ConfiguratorContext<'_>) {
        todo!()
    }

    /// Sets up the Rust project, then waits until the Cargo project model is loaded, the
    /// macros are expanded and all background tasks are finished.
    pub fn configure_project(&self, db: &RoverDb, context: &ConfiguratorContext<'_>) {
        todo!()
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
