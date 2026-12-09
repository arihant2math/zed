//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/command/CargoExecutableRunConfigurationProducer.kt

use rover_base::ids::FileId;
use rover_cargo::project::workspace::{CargoWorkspace, Target};
use rover_cargo::toolchain::{CargoCommandLine, EnvironmentVariablesData, RustChannel};
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;

use super::cargo_command_configuration::CargoCommandConfiguration;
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
        todo!()
    }
}

impl CargoRunConfigurationProducer for CargoExecutableRunConfigurationProducer {
    fn is_configuration_from_context(
        &self,
        configuration: &CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
    ) -> bool {
        todo!()
    }

    fn setup_configuration_from_context(
        &self,
        configuration: &mut CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
        source_element: &mut Option<ContextElement>,
    ) -> bool {
        todo!()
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
    todo!()
}

fn find_binary_target_cargo_workspace(
    db: &RoverDb,
    ws: &CargoWorkspace,
    file: FileId,
) -> Option<ExecutableTarget> {
    todo!()
}
