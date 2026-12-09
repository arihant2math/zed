//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/command/CompositeCargoRunConfigurationProducer.kt

use std::cmp::Ordering;

use crate::runconfig::test::{
    CargoBenchRunConfigurationProducer, CargoTestRunConfigurationProducer,
};

use super::cargo_command_configuration::CargoCommandConfiguration;
use super::cargo_executable_run_configuration_producer::CargoExecutableRunConfigurationProducer;
use super::cargo_run_configuration_producer::{
    CargoRunConfigurationProducer, ConfigurationContext, ConfigurationFromContext, ContextElement,
    Location, RunnerAndConfigurationSettings,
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
        let configurations = self
            .producers
            .iter()
            .filter_map(|it| it.create_configuration_from_context(context))
            .collect();
        sorted_by_comparator(configurations, |first, second| {
            ConfigurationFromContext::compare(context.db, first, second)
        })
        .into_iter()
        .next()
    }

    fn get_preferred_producer_for_context(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<&dyn CargoRunConfigurationProducer> {
        let candidates = self
            .producers
            .iter()
            .filter_map(|it| {
                let configuration = it.create_configuration_from_context(context)?;
                Some((configuration, it.as_ref()))
            })
            .collect();
        sorted_by_comparator(candidates, |(first, _), (second, _)| {
            ConfigurationFromContext::compare(context.db, first, second)
        })
        .into_iter()
        .next()
        .map(|(_, producer)| producer)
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
        let preferred = self.create_preferred_configuration_from_context(context)?;
        context
            .existing_configurations
            .iter()
            .find(|it| is_same(&preferred.configuration, Some(&it.configuration)))
            .cloned()
    }

    fn find_or_create_configuration_from_context(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<ConfigurationFromContext> {
        let mut preferred = self.create_preferred_configuration_from_context(context)?;
        context.location.as_ref()?;
        let location = Location::from_psi_element(context.db, preferred.source_element.clone());
        if location.is_some() {
            let settings = self.find_existing_configuration(context);
            if is_same(
                &preferred.configuration,
                settings.as_ref().map(|it| &it.configuration),
            ) {
                preferred.set_configuration_settings(settings);
            } else {
                context.set_unique_name_if_needed(&mut preferred.configuration);
            }
        }
        Some(preferred)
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
        let producer = self.get_preferred_producer_for_context(context)?;
        let mut configuration = CargoCommandConfiguration::new(context.db, "");
        let mut source_element = context.psi_location().cloned();
        producer
            .setup_configuration_from_context(&mut configuration, context, &mut source_element)
            .then_some(configuration)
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

/// Sorts stably the way `java.util.List.sort` does with a comparator that is not necessarily a
/// total order, which rules out `slice::sort_by`.
fn sorted_by_comparator<T>(items: Vec<T>, cmp: impl Fn(&T, &T) -> Ordering) -> Vec<T> {
    let mut sorted: Vec<T> = Vec::with_capacity(items.len());
    for item in items {
        let index = sorted
            .iter()
            .rposition(|it| cmp(it, &item) != Ordering::Greater)
            .map_or(0, |it| it + 1);
        sorted.insert(index, item);
    }
    sorted
}
