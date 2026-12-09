//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/command/CargoRunConfigurationProducer.kt

use std::cmp::Ordering;

use rover_base::ids::FileId;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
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
        match self {
            ContextElement::Node(node) => {
                Some(ContextElement::Node(node.containing_file(db)?.psi()))
            }
            ContextElement::Directory(_) => Some(self.clone()),
        }
    }

    /// Whether `self` is a proper ancestor of `other` in the tree of directories, files and
    /// syntax nodes.
    fn is_strict_ancestor_of(&self, db: &RoverDb, other: &ContextElement) -> bool {
        match (self, other) {
            (ContextElement::Node(ancestor), ContextElement::Node(node)) => {
                ancestor.node_key() != node.node_key() && ancestor.is_ancestor_of(db, node)
            }
            (ContextElement::Directory(dir), other) => {
                if let ContextElement::Directory(other_dir) = other
                    && dir == other_dir
                {
                    return false;
                }
                match (
                    db.file_path(*dir),
                    other.virtual_file().and_then(|it| db.file_path(it)),
                ) {
                    (Some(dir), Some(path)) => path.starts_with(&dir),
                    _ => false,
                }
            }
            (ContextElement::Node(_), ContextElement::Directory(_)) => false,
        }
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
        psi_element.containing_file(db)?;
        Some(Location { psi_element })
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
        let name = if configuration.name.trim().is_empty() {
            configuration.suggested_name()
        } else {
            configuration.name.clone()
        };
        let is_taken = |candidate: &str| {
            self.existing_configurations
                .iter()
                .any(|it| it.configuration.name == candidate)
        };
        configuration.name = if is_taken(&name) {
            (2..)
                .map(|index| format!("{name} ({index})"))
                .find(|candidate| !is_taken(candidate))
                .expect("an unbounded range always contains an unused name")
        } else {
            name
        };
    }

    /// The context for `location`, with no selection and the same existing configurations.
    fn for_location(&self, location: Location) -> ConfigurationContext<'db> {
        ConfigurationContext::new(
            self.db,
            Some(location),
            None,
            self.existing_configurations.clone(),
        )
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
        if first
            .source_element
            .is_strict_ancestor_of(db, &second.source_element)
        {
            Ordering::Greater
        } else if second
            .source_element
            .is_strict_ancestor_of(db, &first.source_element)
        {
            Ordering::Less
        } else {
            Ordering::Equal
        }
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
        context.location.as_ref()?;
        let mut from_context = self.create_configuration_from_context(context)?;
        let location = Location::from_psi_element(context.db, from_context.source_element.clone());
        if let Some(location) = location {
            let settings = self.find_existing_configuration(&context.for_location(location));
            match settings {
                Some(settings) => from_context.set_configuration_settings(Some(settings)),
                None => context.set_unique_name_if_needed(&mut from_context.configuration),
            }
        }
        Some(from_context)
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
