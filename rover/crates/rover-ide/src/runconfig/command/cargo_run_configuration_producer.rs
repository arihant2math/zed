//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/command/CargoRunConfigurationProducer.kt

use std::cmp::Ordering;

use rover_base::ids::FileId;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;

use super::cargo_command_configuration::CargoCommandConfiguration;

/// A PSI element a run configuration can be created for: a syntax node (a file root included)
/// or a directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContextElement {
    Node(PsiNode<RsNode>),
    Directory(FileId),
}

impl ContextElement {
    pub fn as_element(&self) -> Option<&PsiNode<RsNode>> {
        match self {
            ContextElement::Node(node) => Some(node),
            ContextElement::Directory(_) => None,
        }
    }

    pub fn as_directory(&self) -> Option<FileId> {
        match self {
            ContextElement::Node(_) => None,
            ContextElement::Directory(dir) => Some(*dir),
        }
    }

    /// The file or directory the element belongs to.
    pub fn virtual_file(&self) -> Option<FileId> {
        match self {
            ContextElement::Node(node) => node.file_id(),
            ContextElement::Directory(dir) => Some(*dir),
        }
    }

    /// The file root of a node, the directory itself for a directory.
    pub fn containing_file(&self, db: &RoverDb) -> Option<ContextElement> {
        todo!()
    }
}

impl From<PsiNode<RsNode>> for ContextElement {
    fn from(node: PsiNode<RsNode>) -> ContextElement {
        ContextElement::Node(node)
    }
}

/// The place in the code a run configuration is requested for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    pub psi_element: ContextElement,
}

impl Location {
    pub fn from_psi_element(db: &RoverDb, psi_element: ContextElement) -> Option<Location> {
        todo!()
    }

    pub fn virtual_file(&self) -> Option<FileId> {
        self.psi_element.virtual_file()
    }
}

/// A run configuration that is saved by the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerAndConfigurationSettings {
    pub configuration: CargoCommandConfiguration,
}

/// What a run configuration is requested for: the location and the selected elements, and the
/// configurations that already exist.
pub struct ConfigurationContext<'db> {
    pub db: &'db RoverDb,
    pub location: Option<Location>,
    /// The elements selected in the project view or the editor, if there is a selection.
    pub selected_elements: Option<Vec<ContextElement>>,
    pub existing_configurations: Vec<RunnerAndConfigurationSettings>,
}

impl<'db> ConfigurationContext<'db> {
    pub fn new(
        db: &'db RoverDb,
        location: Option<Location>,
        selected_elements: Option<Vec<ContextElement>>,
        existing_configurations: Vec<RunnerAndConfigurationSettings>,
    ) -> ConfigurationContext<'db> {
        ConfigurationContext {
            db,
            location,
            selected_elements,
            existing_configurations,
        }
    }

    pub fn psi_location(&self) -> Option<&ContextElement> {
        self.location.as_ref().map(|it| &it.psi_element)
    }

    /// Renames `configuration` if its name is taken by an existing configuration.
    pub fn set_unique_name_if_needed(&self, configuration: &mut CargoCommandConfiguration) {
        todo!()
    }
}

/// A configuration created for a context, together with the element it was created for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigurationFromContext {
    pub configuration: CargoCommandConfiguration,
    pub source_element: ContextElement,
    configuration_settings: Option<RunnerAndConfigurationSettings>,
}

impl ConfigurationFromContext {
    pub fn new(
        configuration: CargoCommandConfiguration,
        source_element: ContextElement,
    ) -> ConfigurationFromContext {
        ConfigurationFromContext {
            configuration,
            source_element,
            configuration_settings: None,
        }
    }

    pub fn configuration_settings(&self) -> Option<&RunnerAndConfigurationSettings> {
        self.configuration_settings.as_ref()
    }

    pub fn set_configuration_settings(&mut self, settings: Option<RunnerAndConfigurationSettings>) {
        self.configuration_settings = settings;
    }

    /// Orders the configurations by how well they match the context, the best first: IntelliJ's
    /// `ConfigurationFromContext.COMPARATOR`.
    pub fn compare(
        db: &RoverDb,
        first: &ConfigurationFromContext,
        second: &ConfigurationFromContext,
    ) -> Ordering {
        todo!()
    }
}

/// Creates [`CargoCommandConfiguration`]s from the code the user points at.
pub trait CargoRunConfigurationProducer: Send + Sync {
    fn setup_configuration_from_context(
        &self,
        configuration: &mut CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
        source_element: &mut Option<ContextElement>,
    ) -> bool;

    fn is_configuration_from_context(
        &self,
        configuration: &CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
    ) -> bool;

    fn create_configuration_from_context(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<ConfigurationFromContext> {
        let mut configuration = CargoCommandConfiguration::new(context.db, "");
        let mut source_element = context.psi_location().cloned();
        if !self.setup_configuration_from_context(&mut configuration, context, &mut source_element)
        {
            return None;
        }
        Some(ConfigurationFromContext::new(
            configuration,
            source_element?,
        ))
    }

    fn find_existing_configuration(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<RunnerAndConfigurationSettings> {
        context
            .existing_configurations
            .iter()
            .find(|it| self.is_configuration_from_context(&it.configuration, context))
            .cloned()
    }

    fn find_or_create_configuration_from_context(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<ConfigurationFromContext> {
        todo!()
    }

    fn create_light_configuration(
        &self,
        context: &ConfigurationContext<'_>,
    ) -> Option<CargoCommandConfiguration> {
        let mut configuration = CargoCommandConfiguration::new(context.db, "");
        let mut source_element = context.psi_location().cloned();
        self.setup_configuration_from_context(&mut configuration, context, &mut source_element)
            .then_some(configuration)
    }
}
