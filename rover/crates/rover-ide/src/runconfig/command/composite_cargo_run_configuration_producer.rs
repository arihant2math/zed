//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/command/CompositeCargoRunConfigurationProducer.kt

use crate::runconfig::test::{
    CargoBenchRunConfigurationProducer, CargoTestRunConfigurationProducer,
};

use super::cargo_command_configuration::CargoCommandConfiguration;
use super::cargo_executable_run_configuration_producer::CargoExecutableRunConfigurationProducer;
use super::cargo_run_configuration_producer::{
    CargoRunConfigurationProducer, ConfigurationContext, ConfigurationFromContext, ContextElement,
    RunnerAndConfigurationSettings,
};

/// Aggregates the other Rust run configuration producers and manages the search and creation of
/// run configurations, taking into account the configurations the other producers can create.
///
/// If an existing configuration matches the context, comparing it with the configurations other
/// producers can create is skipped by the default search, even if those match the context
/// better (see <https://github.com/intellij-rust/intellij-rust/issues/1252>).
pub struct CompositeCargoRunConfigurationProducer {
    producers: Vec<Box<dyn CargoRunConfigurationProducer>>,
}

impl CompositeCargoRunConfigurationProducer {
    pub fn new() -> CompositeCargoRunConfigurationProducer {
        CompositeCargoRunConfigurationProducer {
            producers: vec![
                Box::new(CargoExecutableRunConfigurationProducer::new()),
                Box::new(CargoTestRunConfigurationProducer::new()),
                Box::new(CargoBenchRunConfigurationProducer::new()),
            ],
        }
    }

    fn create_preferred_configuration_from_context(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<ConfigurationFromContext> {
        todo!()
    }

    fn get_preferred_producer_for_context(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<&dyn CargoRunConfigurationProducer> {
        todo!()
    }
}

impl Default for CompositeCargoRunConfigurationProducer {
    fn default() -> CompositeCargoRunConfigurationProducer {
        CompositeCargoRunConfigurationProducer::new()
    }
}

impl CargoRunConfigurationProducer for CompositeCargoRunConfigurationProducer {
    fn find_existing_configuration(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<RunnerAndConfigurationSettings> {
        todo!()
    }

    fn find_or_create_configuration_from_context(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<ConfigurationFromContext> {
        todo!()
    }

    fn is_configuration_from_context(
        &self,
        configuration: &CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
    ) -> bool {
        self.producers
            .iter()
            .any(|it| it.is_configuration_from_context(configuration, context))
    }

    fn setup_configuration_from_context(
        &self,
        configuration: &mut CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
        source_element: &mut Option<ContextElement>,
    ) -> bool {
        self.producers
            .iter()
            .any(|it| it.setup_configuration_from_context(configuration, context, source_element))
    }

    fn create_light_configuration(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<CargoCommandConfiguration> {
        todo!()
    }
}

/// Whether the configurations run the same command, the same way, in the same place.
fn is_same(
    configuration: &CargoCommandConfiguration,
    other: Option<&CargoCommandConfiguration>,
) -> bool {
    other.is_some_and(|other| {
        configuration.channel == other.channel
            && configuration.command == other.command
            && configuration.backtrace == other.backtrace
            && configuration.working_directory == other.working_directory
    })
}
