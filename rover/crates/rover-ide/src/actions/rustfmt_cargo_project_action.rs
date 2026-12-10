//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RustfmtCargoProjectAction.kt

use std::sync::Arc;

use camino::Utf8Path;
use rover_base::cancel::CancellationToken;
use rover_base::notifications::NotificationSink;
use rover_base::openapiext::{RsProcessExecutionExceptionKind, is_unit_test_mode};
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::{
    RustProjectSettingsService, RustfmtProjectSettingsService, toolchain,
};
use rover_cargo::toolchain::tools::{
    CargoProjectContext, CargoProjectInfo, Rustfmt, RustfmtArgs, RustfmtExt,
};
use rover_db::RoverDb;

use crate::runconfig::utils::get_appropriate_cargo_project;

/// Reformats the whole Cargo project with `cargo fmt`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RustfmtCargoProjectAction;

impl RustfmtCargoProjectAction {
    /// Whether the action is enabled: there is a Cargo project for `file`, the file the action
    /// is invoked on, and a toolchain to run rustfmt with.
    pub fn update(&self, db: &RoverDb, file: Option<&VfsPath>) -> bool {
        self.get_context(db, file).is_some()
    }

    /// Runs `cargo fmt` on the Cargo project of `file` and refreshes the files of the project,
    /// stopping when `cancellation` is cancelled. Missing rustfmt and failures are reported to
    /// `notifications`.
    pub fn action_performed(
        &self,
        db: &RoverDb,
        file: Option<&VfsPath>,
        cancellation: &CancellationToken,
        notifications: &dyn NotificationSink,
    ) {
        let Some((cargo_project, rustfmt)) = self.get_context(db, file) else {
            return;
        };
        if rustfmt.check_need_install(cargo_project.working_directory(), notifications) {
            return;
        }

        let settings = db.service::<RustfmtProjectSettingsService>();
        let args = RustfmtArgs {
            additional_arguments: settings.additional_arguments(),
            channel: settings.channel(),
            envs: settings.envs().into_iter().collect(),
        };
        let context = CargoProjectContextOf {
            cargo_project: cargo_project.clone(),
            use_offline: db
                .try_service::<RustProjectSettingsService>()
                .is_some_and(|settings| settings.use_offline()),
        };
        let result = rustfmt.reformat_cargo_project(
            &context,
            cargo_project.working_directory(),
            &args,
            cancellation,
            notifications,
        );
        if let Err(error) = result {
            if matches!(error.kind, RsProcessExecutionExceptionKind::Canceled { .. }) {
                return;
            }
            // Just easy way to know that something wrong happened
            if is_unit_test_mode() {
                panic!("{error}");
            }
            return;
        }

        let Some(root_dir) = cargo_project.root_dir() else {
            return;
        };
        db.vfs().refresh(&root_dir);
    }

    fn get_context(
        &self,
        db: &RoverDb,
        file: Option<&VfsPath>,
    ) -> Option<(Arc<CargoProject>, Rustfmt)> {
        let cargo_project = get_appropriate_cargo_project(db, file, None)?;
        let toolchain = db
            .try_service::<RustProjectSettingsService>()
            .and_then(|settings| toolchain(&settings))?;
        Some((cargo_project, toolchain.rustfmt()))
    }
}

/// The context of the commands run in a single Cargo project.
struct CargoProjectContextOf {
    cargo_project: Arc<CargoProject>,
    use_offline: bool,
}

impl CargoProjectContext for CargoProjectContextOf {
    fn find_cargo_project(
        &self,
        _additional_args: &[String],
        _working_directory: Option<&Utf8Path>,
    ) -> Option<CargoProjectInfo> {
        Some(CargoProjectInfo {
            workspace: self.cargo_project.workspace().cloned(),
            rustc_version: self
                .cargo_project
                .rustc_info()
                .and_then(|it| it.version.clone()),
        })
    }

    fn use_offline(&self) -> bool {
        self.use_offline
    }
}
