//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsBuildAction.kt

use std::sync::Arc;

use camino::Utf8Path;
use rover_base::cancel::CancellationToken;
use rover_base::openapiext::CommandLineExt;
use rover_base::vfs::{Vfs, VfsPath};
use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::settings::{RustProjectSettingsService, toolchain};
use rover_cargo::toolchain::CargoCommandLine;
use rover_cargo::toolchain::tools::{CargoExt, CargoProjectContext, CargoProjectInfo};
use rover_db::RoverDb;

use crate::runconfig::utils::{build_project, has_cargo_project};

/// Builds all Cargo projects of the workspace.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsBuildAction;

impl RsBuildAction {
    pub fn action_performed(&self, db: &RoverDb) {
        self.perform_for_context(db);
    }

    pub fn perform_for_context(&self, db: &RoverDb) {
        let Some(toolchain) = db
            .try_service::<RustProjectSettingsService>()
            .and_then(|settings| toolchain(&settings))
        else {
            tracing::warn!("cannot build the project: no Rust toolchain specified");
            return;
        };

        let context = DbCargoProjectContext::new(db);
        for (cargo_project, command_line) in build_project(db) {
            let command_line = CargoCommandLine {
                emulate_terminal: false,
                ..command_line
            };
            let result = toolchain
                .cargo_or_wrapper(Some(cargo_project.working_directory()))
                .to_general_command_line(&context, &command_line)
                .execute(&CancellationToken::never(), None, None, None);
            if let Err(error) = result {
                tracing::error!(
                    "failed to build the Cargo project {}: {error}",
                    cargo_project.manifest()
                );
            }
        }
    }

    /// Whether the action is enabled: there is a Cargo project to build.
    pub fn update(&self, db: &RoverDb) -> bool {
        has_cargo_project(db)
    }
}

/// The Cargo project state Cargo command lines depend on, detached from the database.
pub(crate) struct DbCargoProjectContext {
    service: Option<Arc<dyn CargoProjectsService>>,
    vfs: Arc<Vfs>,
    use_offline: bool,
}

impl DbCargoProjectContext {
    pub(crate) fn new(db: &RoverDb) -> DbCargoProjectContext {
        DbCargoProjectContext {
            service: db.cargo_projects(),
            vfs: db.vfs().clone(),
            use_offline: db
                .try_service::<RustProjectSettingsService>()
                .is_some_and(|settings| settings.use_offline()),
        }
    }

    fn find_project(
        &self,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<Arc<CargoProject>> {
        let service = self.service.as_ref()?;
        let all_projects = service.all_projects();
        if let [single] = all_projects.as_slice() {
            return Some(single.clone());
        }
        let manifest_dir = additional_args
            .iter()
            .position(|it| it == "--manifest-path")
            .and_then(|index| additional_args.get(index + 1))
            .and_then(|path| Utf8Path::new(path).parent());
        manifest_dir
            .into_iter()
            .chain(working_directory)
            .find_map(|dir| {
                let file = self.vfs.find_file(&VfsPath::new_local(dir))?.path();
                service.find_project_for_file(&file)
            })
    }
}

impl CargoProjectContext for DbCargoProjectContext {
    fn find_cargo_project(
        &self,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<CargoProjectInfo> {
        let project = self.find_project(additional_args, working_directory)?;
        Some(CargoProjectInfo {
            workspace: project.workspace().cloned(),
            rustc_version: project.rustc_info().and_then(|it| it.version.clone()),
        })
    }

    fn use_offline(&self) -> bool {
        self.use_offline
    }
}
