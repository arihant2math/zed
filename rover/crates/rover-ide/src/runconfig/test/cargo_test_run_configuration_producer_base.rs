//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoTestRunConfigurationProducerBase.kt

use std::fmt;

use rover_base::ids::FileId;
use rover_base::stdext::UtilsStrExt;
use rover_cargo::project::workspace::Target;
use rover_cargo::toolchain::{CargoCommandLine, EnvironmentVariablesData, RustChannel};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsQualifiedNamedElement, RsQualifiedNamedElement};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::literal::RS_RAW_PREFIX;
use rover_syntax::names_validator::RsNamesValidator;

use crate::runconfig::command::{
    CargoCommandConfiguration, CargoRunConfigurationProducer, ConfigurationContext,
};

/// An element run configurations are created from, IntelliJ's `PsiElement` as found in a
/// `ConfigurationContext`: an element of a syntax tree (including files) or a directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PsiElementOrDirectory {
    Element(PsiNode<RsNode>),
    Directory(FileId),
}

impl PsiElementOrDirectory {
    pub fn as_element(&self) -> Option<&PsiNode<RsNode>> {
        match self {
            PsiElementOrDirectory::Element(element) => Some(element),
            PsiElementOrDirectory::Directory(_) => None,
        }
    }

    pub fn as_directory(&self) -> Option<FileId> {
        match self {
            PsiElementOrDirectory::Element(_) => None,
            PsiElementOrDirectory::Directory(dir) => Some(*dir),
        }
    }
}

impl From<PsiNode<RsNode>> for PsiElementOrDirectory {
    fn from(element: PsiNode<RsNode>) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Element(element)
    }
}

/// Creates a test configuration for the given elements; the flag tells whether the elements
/// may be replaced by their ancestors.
pub type TestConfigProvider<P> = Box<
    dyn Fn(&P, &RoverDb, &[PsiElementOrDirectory], bool) -> Option<Box<dyn TestConfig>>
        + Send
        + Sync,
>;

/// The shared logic of the `cargo test` and `cargo bench` run configuration producers.
pub trait CargoTestRunConfigurationProducerBase: Sized + 'static {
    fn command_name(&self) -> &str;

    fn test_config_providers(&self) -> &[TestConfigProvider<Self>];

    fn test_config_providers_mut(&mut self) -> &mut Vec<TestConfigProvider<Self>>;

    fn register_config_provider(
        &mut self,
        provider: impl Fn(&Self, &RoverDb, &[PsiElementOrDirectory], bool) -> Option<Box<dyn TestConfig>>
        + Send
        + Sync
        + 'static,
    ) {
        self.test_config_providers_mut().push(Box::new(provider));
    }

    fn register_directory_config_provider(
        &mut self,
        provider: impl Fn(&Self, &RoverDb, FileId) -> Option<Box<dyn TestConfig>>
        + Send
        + Sync
        + 'static,
    ) {
        self.register_config_provider(move |producer, db, elements, _| match elements {
            [PsiElementOrDirectory::Directory(dir)] => provider(producer, db, *dir),
            _ => None,
        });
    }

    fn find_test_config(
        &self,
        db: &RoverDb,
        elements: &[PsiElementOrDirectory],
        climb_up: bool,
    ) -> Option<Box<dyn TestConfig>> {
        self.test_config_providers()
            .iter()
            .find_map(|provider| provider(self, db, elements, climb_up))
    }

    fn find_test_config_configuration_context(
        &self,
        db: &RoverDb,
        context: &ConfigurationContext,
    ) -> Option<Box<dyn TestConfig>> {
        todo!()
    }

    fn create_config_for_directory(&self, db: &RoverDb, dir: FileId) -> Option<Box<dyn TestConfig>> {
        todo!()
    }

    fn create_config_for_multiple_files(
        &self,
        db: &RoverDb,
        elements: &[PsiElementOrDirectory],
        climb_up: bool,
    ) -> Option<Box<dyn TestConfig>> {
        todo!()
    }

    fn create_config_for<T: RsQualifiedNamedElement + FromPsiNode>(
        &self,
        db: &RoverDb,
        elements: &[PsiElementOrDirectory],
        climb_up: bool,
    ) -> Option<Box<dyn TestConfig>> {
        todo!()
    }

    fn find_element<T: FromPsiNode>(
        &self,
        db: &RoverDb,
        base: &PsiElementOrDirectory,
        climb_up: bool,
    ) -> Option<T> {
        todo!()
    }

    fn is_suitable(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        is_suitable_base(db, element)
    }

    fn is_ignored_test(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        todo!()
    }
}

impl<P: CargoTestRunConfigurationProducerBase> CargoRunConfigurationProducer for P {
    fn is_configuration_from_context(
        &self,
        db: &RoverDb,
        configuration: &CargoCommandConfiguration,
        context: &ConfigurationContext,
    ) -> bool {
        todo!()
    }

    fn setup_configuration_from_context(
        &self,
        db: &RoverDb,
        configuration: &mut CargoCommandConfiguration,
        context: &ConfigurationContext,
        source_element: &mut Option<PsiElementOrDirectory>,
    ) -> bool {
        todo!()
    }
}

/// The base suitability check of [`CargoTestRunConfigurationProducerBase::is_suitable`]: the
/// element belongs to a workspace crate.
pub(crate) fn is_suitable_base(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    todo!()
}

/// The Rust files of the crate roots of the workspace targets located under `dir`.
fn directory_targets(db: &RoverDb, dir: FileId) -> Vec<RsFile> {
    todo!()
}

/// Converts a crate relative path to a test path: chops off the leading `::`, since
/// `crate_relative_path` always returns a fully-qualified path, and escapes keywords.
pub(crate) fn config_path(path: Option<&str>) -> Option<String> {
    let path = path?;
    let path = path.strip_prefix("::").unwrap_or(path);
    Some(
        path.split("::")
            .map(escape_path_fragment)
            .collect::<Vec<_>>()
            .join("::"),
    )
}

fn escape_path_fragment(fragment: &str) -> String {
    if RsNamesValidator::is_keyword(fragment) {
        format!("{RS_RAW_PREFIX}{fragment}")
    } else {
        fragment.to_owned()
    }
}

pub fn get_source_element(
    db: &RoverDb,
    element: &AnyRsQualifiedNamedElement,
) -> Option<AnyRsQualifiedNamedElement> {
    todo!()
}

/// A test run configuration that can be created from a context.
pub trait TestConfig: fmt::Debug {
    fn command_name(&self) -> &str;

    fn path(&self) -> String;

    fn exact(&self) -> bool;

    fn targets(&self) -> Vec<Target>;

    fn configuration_name(&self, db: &RoverDb) -> String;

    fn source_element(&self) -> PsiElementOrDirectory;

    fn original_element(&self) -> PsiElementOrDirectory {
        self.source_element()
    }

    fn is_ignored(&self) -> bool {
        false
    }

    fn is_doctest(&self) -> bool {
        false
    }

    fn cargo_command_line(&self) -> CargoCommandLine {
        let mut command_line = CargoCommandLine::for_targets(
            &self.targets(),
            self.command_name(),
            vec![self.path()],
            RustChannel::Default,
            EnvironmentVariablesData::default(),
            true,
            self.is_doctest(),
        );
        if self.exact() {
            command_line = command_line.with_positional_argument("--exact");
        }
        if self.is_ignored() {
            command_line = command_line.with_positional_argument("--ignored");
        }
        command_line
    }
}

#[derive(Debug, Clone)]
struct DirectoryTestConfig {
    command_name: String,
    targets: Vec<Target>,
    source_element: FileId,
}

impl TestConfig for DirectoryTestConfig {
    fn command_name(&self) -> &str {
        &self.command_name
    }

    fn path(&self) -> String {
        String::new()
    }

    fn exact(&self) -> bool {
        false
    }

    fn targets(&self) -> Vec<Target> {
        self.targets.clone()
    }

    fn configuration_name(&self, db: &RoverDb) -> String {
        let name = db
            .vfs()
            .file(self.source_element)
            .map(|dir| dir.name())
            .unwrap_or_default();
        format!("{} in '{name}'", self.command_name.pluralize().capitalized())
    }

    fn source_element(&self) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Directory(self.source_element)
    }
}

#[derive(Debug, Clone)]
struct MultipleFileTestConfig {
    command_name: String,
    targets: Vec<Target>,
    source_element: PsiElementOrDirectory,
}

impl TestConfig for MultipleFileTestConfig {
    fn command_name(&self) -> &str {
        &self.command_name
    }

    fn path(&self) -> String {
        String::new()
    }

    fn exact(&self) -> bool {
        false
    }

    fn targets(&self) -> Vec<Target> {
        self.targets.clone()
    }

    fn configuration_name(&self, _db: &RoverDb) -> String {
        format!("{} multiple selected files", self.command_name.capitalized())
    }

    fn source_element(&self) -> PsiElementOrDirectory {
        self.source_element.clone()
    }
}

#[derive(Debug, Clone)]
pub struct SingleItemTestConfig {
    pub command_name: String,
    pub path: String,
    pub target: Target,
    pub source_element: AnyRsElement,
    pub original_element: AnyRsElement,
    pub is_ignored: bool,
}

impl TestConfig for SingleItemTestConfig {
    fn command_name(&self) -> &str {
        &self.command_name
    }

    fn path(&self) -> String {
        self.path.clone()
    }

    fn exact(&self) -> bool {
        matches!(self.source_element, AnyRsElement::Function(_))
    }

    fn targets(&self) -> Vec<Target> {
        vec![self.target.clone()]
    }

    fn configuration_name(&self, db: &RoverDb) -> String {
        todo!()
    }

    fn source_element(&self) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Element(self.source_element.psi())
    }

    fn original_element(&self) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Element(self.original_element.psi())
    }

    fn is_ignored(&self) -> bool {
        self.is_ignored
    }
}
