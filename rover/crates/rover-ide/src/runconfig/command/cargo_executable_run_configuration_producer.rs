//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/command/CargoExecutableRunConfigurationProducer.kt

use rover_base::ids::FileId;
use rover_cargo::project::workspace::{CargoWorkspace, Target};
use rover_cargo::toolchain::{CargoCommandLine, EnvironmentVariablesData, RustChannel};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{RsElementExt, RsFunctionExt};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;

use super::cargo_command_configuration::CargoCommandConfiguration;
use crate::runconfig::utils::UtilsCargoCommandLineExt;

use super::cargo_run_configuration_producer::{
    CargoRunConfigurationProducer, ConfigurationContext, ContextElement, Location,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoExecutableRunConfigurationProducer;

impl CargoExecutableRunConfigurationProducer {
    pub fn new() -> CargoExecutableRunConfigurationProducer {
        CargoExecutableRunConfigurationProducer
    }

    pub fn is_main_function(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> bool {
        if !fn_.is_main(db) {
            return false;
        }
        let Some(ws) = fn_.cargo_workspace(db) else {
            return false;
        };
        let Some(file) = fn_.psi().file_id() else {
            return false;
        };
        find_binary_target_cargo_workspace(db, &ws, file).is_some()
    }
}

impl CargoRunConfigurationProducer for CargoExecutableRunConfigurationProducer {
    fn is_configuration_from_context(
        &self,
        configuration: &CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
    ) -> bool {
        let Some(location) = &context.location else {
            return false;
        };
        let Some(target) = find_binary_target_location(context.db, location) else {
            return false;
        };
        configuration.can_be_from(&target.cargo_command_line)
    }

    fn setup_configuration_from_context(
        &self,
        configuration: &mut CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
        source_element: &mut Option<ContextElement>,
    ) -> bool {
        let db = context.db;
        let Some(location) = &context.location else {
            return false;
        };
        let Some(target) = find_binary_target_location(db, location) else {
            return false;
        };
        let main_fn = location
            .psi_element
            .as_element()
            .and_then(|it| it.ancestor_strict::<PsiNode<RsFunction>>(db))
            .filter(|it| CargoExecutableRunConfigurationProducer::is_main_function(db, it));
        *source_element = match main_fn {
            Some(fn_) => Some(ContextElement::Node(fn_.psi())),
            None => context.psi_location().and_then(|it| it.containing_file(db)),
        };

        configuration.name = target.configuration_name;
        let cmd = target.cargo_command_line.merge_with_default(configuration);
        configuration.set_from_cmd(&cmd);
        true
    }
}

struct ExecutableTarget {
    configuration_name: String,
    cargo_command_line: CargoCommandLine,
}

impl ExecutableTarget {
    fn new(target: &Target) -> ExecutableTarget {
        ExecutableTarget {
            configuration_name: format!("Run {}", target.name()),
            cargo_command_line: CargoCommandLine::for_target(
                target,
                "run",
                Vec::new(),
                RustChannel::Default,
                EnvironmentVariablesData::default(),
                true,
            ),
        }
    }
}

fn find_binary_target_location(db: &RoverDb, location: &Location) -> Option<ExecutableTarget> {
    let file = location.virtual_file()?;
    let rs_file = RsFile::from_file_id(db, file)?;
    let ws = rs_file.cargo_workspace(db)?;
    find_binary_target_cargo_workspace(db, &ws, file)
}

fn find_binary_target_cargo_workspace(
    db: &RoverDb,
    ws: &CargoWorkspace,
    file: FileId,
) -> Option<ExecutableTarget> {
    let target = ws.find_target_by_crate_root(&db.file_path(file)?)?;
    if !target.kind().is_bin() && !target.kind().is_example_bin() {
        return None;
    }
    Some(ExecutableTarget::new(&target))
}
