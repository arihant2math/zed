//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoTestRunConfigurationProducerBase.kt

use std::fmt;

use rover_base::ids::FileId;
use rover_base::stdext::UtilsStrExt;
use rover_cargo::project::model::impl_::CargoProjectImplExt;
use rover_cargo::project::workspace::{PackageOrigin, Target};
use rover_cargo::toolchain::{CargoCommandLine, EnvironmentVariablesData, RustChannel};
use rover_core::crate_::CrateExt;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, PsiElementFileIdExt, RsDocAndAttributeOwnerExt,
    RsDocAndAttributeOwnerRsOuterAttributeOwnerExt, RsElementExt, RsMod, RsQualifiedNamedElement,
    RsReferenceElement, RsReferenceElementBase,
};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::literal::RS_RAW_PREFIX;
use rover_syntax::names_validator::RsNamesValidator;
use rustc_hash::FxHashSet;

use crate::runconfig::command::{
    CargoCommandConfiguration, CargoRunConfigurationProducer, ConfigurationContext, ContextElement,
};
use crate::runconfig::utils::UtilsCargoCommandLineExt;

/// An element run configurations are created from, IntelliJ's `PsiElement` as found in a
/// `ConfigurationContext`: an element of a syntax tree (including files) or a directory.
pub type PsiElementOrDirectory = ContextElement;

/// Creates a test configuration for the given elements; the flag tells whether the elements
/// may be replaced by their ancestors.
pub type TestConfigProvider<P> = Box<
    dyn Fn(&P, &RoverDb, &[PsiElementOrDirectory], bool) -> Option<Box<dyn TestConfig>>
        + Send
        + Sync,
>;

/// The shared logic of the `cargo test` and `cargo bench` run configuration producers.
pub trait CargoTestRunConfigurationProducerBase: Send + Sync + Sized + 'static {
    fn command_name(&self) -> &str;

    fn test_config_providers(&self) -> &[TestConfigProvider<Self>];

    fn test_config_providers_mut(&mut self) -> &mut Vec<TestConfigProvider<Self>>;

    fn register_config_provider(
        &mut self,
        provider: impl Fn(
            &Self,
            &RoverDb,
            &[PsiElementOrDirectory],
            bool,
        ) -> Option<Box<dyn TestConfig>>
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
        context: &ConfigurationContext<'_>,
    ) -> Option<Box<dyn TestConfig>> {
        let elements = match &context.selected_elements {
            Some(elements) => elements.clone(),
            None => vec![context.psi_location()?.clone()],
        };
        self.find_test_config(db, &elements, true)
    }

    fn create_config_for_directory(
        &self,
        db: &RoverDb,
        dir: FileId,
    ) -> Option<Box<dyn TestConfig>> {
        let files = directory_targets(db, dir)
            .into_iter()
            .map(|file| PsiElementOrDirectory::Node(file.psi()))
            .collect::<Vec<_>>();
        let files_config = self.create_config_for_multiple_files(db, &files, false)?;

        let source_root = dir.source_root(db)?;
        if source_root.name() != self.command_name().pluralize() {
            return None;
        }

        Some(Box::new(DirectoryTestConfig {
            command_name: self.command_name().to_owned(),
            targets: files_config.targets(),
            source_element: dir,
        }))
    }

    fn create_config_for_multiple_files(
        &self,
        db: &RoverDb,
        elements: &[PsiElementOrDirectory],
        climb_up: bool,
    ) -> Option<Box<dyn TestConfig>> {
        let mut mod_configs = elements
            .iter()
            .filter_map(|element| {
                self.create_config_for::<AnyRsMod>(db, std::slice::from_ref(element), climb_up)
            })
            .collect::<Vec<_>>();

        if mod_configs.len() == 1 {
            return mod_configs.pop();
        }

        let targets = mod_configs
            .iter()
            .flat_map(|config| config.targets())
            .collect::<Vec<_>>();
        if targets.len() <= 1 {
            return None;
        }

        // If the selection spans more than one package, bail out.
        if targets
            .iter()
            .any(|target| target.pkg() != targets[0].pkg())
        {
            return None;
        }

        Some(Box::new(MultipleFileTestConfig {
            command_name: self.command_name().to_owned(),
            targets,
            source_element: mod_configs[0].source_element(),
        }))
    }

    fn create_config_for<T: RsQualifiedNamedElement + FromPsiNode>(
        &self,
        db: &RoverDb,
        elements: &[PsiElementOrDirectory],
        climb_up: bool,
    ) -> Option<Box<dyn TestConfig>> {
        let mut candidates = elements
            .iter()
            .filter_map(|element| {
                let original_element = self.find_element::<T>(db, element, climb_up)?;
                let original_element =
                    AnyRsQualifiedNamedElement::from_psi_node(original_element.psi())?;
                let source_element = get_source_element(db, &original_element)?;
                Some((original_element, source_element))
            })
            .filter(|(_, source_element)| {
                self.is_suitable(db, &source_element.psi())
                    && source_element.containing_cargo_target(db).is_some()
            });
        let (original_element, source_element) = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }

        let target = source_element.containing_cargo_target(db)?;
        let path = config_path(source_element.crate_relative_path(db).as_deref())?;
        let is_ignored = self.is_ignored_test(db, &source_element.psi());
        let exact = source_element
            .psi()
            .cast::<RsFunction>()
            .is_some_and(|function| !is_parameterized_test(db, &function));
        Some(Box::new(SingleItemTestConfig {
            command_name: self.command_name().to_owned(),
            path,
            target,
            source_element: AnyRsElement::from_psi_node(source_element.psi())?,
            original_element: AnyRsElement::from_psi_node(original_element.psi())?,
            is_ignored,
            exact,
        }))
    }

    fn find_element<T: FromPsiNode>(
        &self,
        db: &RoverDb,
        base: &PsiElementOrDirectory,
        climb_up: bool,
    ) -> Option<T> {
        let node = base.as_element()?;
        if let Some(element) = T::from_psi_node(node.clone()) {
            return Some(element);
        }
        if !climb_up {
            return None;
        }
        node.ancestor_or_self::<T>(db)
    }

    fn is_suitable(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        is_suitable_base(db, element)
    }

    fn is_ignored_test(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        element
            .cast::<RsFunction>()
            .is_some_and(|function| function.find_outer_attr(db, "ignore").is_some())
    }
}

impl<P: CargoTestRunConfigurationProducerBase> CargoRunConfigurationProducer for P {
    fn is_configuration_from_context(
        &self,
        configuration: &CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
    ) -> bool {
        let Some(test_config) = self.find_test_config_configuration_context(context.db, context)
        else {
            return false;
        };
        configuration.can_be_from(&test_config.cargo_command_line())
    }

    fn setup_configuration_from_context(
        &self,
        configuration: &mut CargoCommandConfiguration,
        context: &ConfigurationContext<'_>,
        source_element: &mut Option<ContextElement>,
    ) -> bool {
        let db = context.db;
        let Some(test_config) = self.find_test_config_configuration_context(db, context) else {
            return false;
        };
        *source_element = Some(test_config.original_element());
        configuration.name = test_config.configuration_name(db);
        let cmd = test_config
            .cargo_command_line()
            .merge_with_default(configuration);
        configuration.set_from_cmd(&cmd);
        true
    }
}

/// The base suitability check of [`CargoTestRunConfigurationProducerBase::is_suitable`]: the
/// element belongs to a workspace crate.
pub(crate) fn is_suitable_base(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    element
        .containing_crate(db)
        .as_not_fake()
        .is_some_and(|crate_| crate_.origin() == PackageOrigin::Workspace)
}

/// Test attribute macros turning a function into a module of tests named after it, one per
/// case: `#[rstest]` with `#[case]`s or `#[values]`, `#[test_case(..)]`, `#[test_matrix(..)]`.
/// Matching such a function exactly would run none of its tests.
const PARAMETERIZED_TEST_ATTRIBUTES: [&str; 3] = ["rstest", "test_case", "test_matrix"];

/// Whether `function` is expanded into several tests by a parameterized test attribute.
pub fn is_parameterized_test(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
    function
        .query_attributes(db)
        .meta_items
        .iter()
        .filter_map(|meta_item| meta_item.path(db)?.reference_name(db))
        .any(|name| PARAMETERIZED_TEST_ATTRIBUTES.contains(&name.as_str()))
}

/// The Rust files of the crate roots of the workspace targets located under `dir`.
fn directory_targets(db: &RoverDb, dir: FileId) -> Vec<RsFile> {
    let (Some(root_path), Some(projects)) = (db.file_path(dir), db.cargo_projects()) else {
        return Vec::new();
    };
    let mut seen = FxHashSet::default();
    projects
        .all_targets()
        .into_iter()
        .filter(|target| target.pkg().origin() == PackageOrigin::Workspace)
        .filter_map(|target| Some(db.vfs().find_file(&target.crate_root())?.file_id()))
        .filter(|&file_id| seen.insert(file_id))
        .filter(|&file_id| {
            db.file_path(file_id)
                .is_some_and(|path| path.starts_with(&root_path))
        })
        .filter_map(|file_id| RsFile::from_file_id(db, file_id))
        .collect()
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
    match element {
        AnyRsQualifiedNamedElement::ModDeclItem(item) => item
            .reference(db)?
            .resolve(db)?
            .cast::<AnyRsQualifiedNamedElement>(),
        _ => Some(element.clone()),
    }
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

    /// The test name filters passed to the test harness.
    fn filters(&self) -> Vec<String> {
        let path = self.path();
        if path.is_empty() {
            Vec::new()
        } else {
            vec![path]
        }
    }

    /// The command running the tests. Test name filters always follow `--`: before it, Cargo
    /// takes a single `TESTNAME` only and may mistake a filter for an option value.
    fn cargo_command_line(&self) -> CargoCommandLine {
        let filters = self.filters();
        let mut test_arguments = Vec::new();
        if self.exact() && !filters.is_empty() {
            test_arguments.push("--exact".to_owned());
        }
        if self.is_ignored() {
            test_arguments.push("--ignored".to_owned());
        }
        let mut additional_arguments = Vec::new();
        if !filters.is_empty() || !test_arguments.is_empty() {
            additional_arguments.push("--".to_owned());
            additional_arguments.extend(filters);
            additional_arguments.extend(test_arguments);
        }
        CargoCommandLine::for_targets(
            &self.targets(),
            self.command_name(),
            additional_arguments,
            RustChannel::Default,
            EnvironmentVariablesData::default(),
            true,
            self.is_doctest(),
        )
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
        format!(
            "{} in '{name}'",
            self.command_name.pluralize().capitalized()
        )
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
        format!(
            "{} multiple selected files",
            self.command_name.capitalized()
        )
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
    /// Whether the path names a single test rather than a module or a function expanded into
    /// several tests.
    pub exact: bool,
}

impl TestConfig for SingleItemTestConfig {
    fn command_name(&self) -> &str {
        &self.command_name
    }

    fn path(&self) -> String {
        self.path.clone()
    }

    fn exact(&self) -> bool {
        self.exact
    }

    fn targets(&self) -> Vec<Target> {
        vec![self.target.clone()]
    }

    fn configuration_name(&self, db: &RoverDb) -> String {
        let mut name = self.command_name.capitalized();
        name.push(' ');

        let Some(mod_) = self.source_element.cast::<AnyRsMod>() else {
            name.push_str(&self.path);
            return name;
        };

        let mod_name = mod_.mod_name(db).unwrap_or_default();
        if matches!(mod_name.as_str(), "test" | "tests") {
            if let Some(parent_name) = mod_.super_(db).and_then(|parent| parent.mod_name(db)) {
                name.push_str(&parent_name);
            }
            name.push_str("::");
        }
        name.push_str(&mod_name);
        name
    }

    fn source_element(&self) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Node(self.source_element.psi())
    }

    fn original_element(&self) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Node(self.original_element.psi())
    }

    fn is_ignored(&self) -> bool {
        self.is_ignored
    }
}
