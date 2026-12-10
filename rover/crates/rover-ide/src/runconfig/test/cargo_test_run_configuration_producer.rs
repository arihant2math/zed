//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoTestRunConfigurationProducer.kt

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::openapiext::{UtilsVirtualFileExt as _, is_unit_test_mode};
use rover_base::stdext::UtilsStrExt;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{Package, PackageOrigin, Target};
use rover_cargo::toolchain::CargoCommandLine;
use rover_core::doc::psi::{
    RsDocCodeFence, RsDocCodeFenceExt as _, RsDocCommentExt as _, RsDocElement as _,
};
use rover_core::injected::DoctestInfo;
use rover_core::psi::completion_utils::original_or_self;
use rover_core::psi::element::{AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsItemElement, AnyRsQualifiedNamedElement,
    RsDocAndAttributeOwnerRsOuterAttributeOwnerExt as _, RsElementExt as _,
    RsElementFileIdExt as _, RsFunctionExt as _, RsItemsOwnerExt as _, RsMacroCallExt as _,
    RsQualifiedNamedElement as _,
};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsMacroCall, RsModDeclItem};

use super::cargo_test_run_configuration_producer_base::{
    CargoTestRunConfigurationProducerBase, PsiElementOrDirectory, TestConfig, TestConfigProvider,
    config_path, is_parameterized_test, is_suitable_base,
};

/// Produces `cargo test` run configurations for test functions, modules, doctests, files,
/// directories, packages and projects.
pub struct CargoTestRunConfigurationProducer {
    test_config_providers: Vec<TestConfigProvider<CargoTestRunConfigurationProducer>>,
}

impl CargoTestRunConfigurationProducer {
    pub fn new() -> CargoTestRunConfigurationProducer {
        let mut producer = CargoTestRunConfigurationProducer {
            test_config_providers: Vec::new(),
        };
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for::<PsiNode<RsModDeclItem>>(db, elements, climb_up)
        });
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for_doc_test(db, elements, climb_up)
        });
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for::<PsiNode<RsFunction>>(db, elements, climb_up)
        });
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for_macro_call(db, elements, climb_up)
        });
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for::<AnyRsMod>(db, elements, climb_up)
        });
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for_multiple_files(db, elements, climb_up)
        });
        producer.register_directory_config_provider(|producer, db, dir| {
            producer.create_config_for_directory(db, dir)
        });
        producer.register_directory_config_provider(|producer, db, dir| {
            producer.create_config_for_cargo_project(db, dir)
        });
        producer.register_directory_config_provider(|producer, db, dir| {
            producer.create_config_for_cargo_package(db, dir)
        });
        producer
    }

    fn create_config_for_cargo_project(
        &self,
        db: &RoverDb,
        dir: FileId,
    ) -> Option<Box<dyn TestConfig>> {
        let dir_path = db.vfs().file(dir)?.path_as_path();
        let cargo_project = dir.find_cargo_project(db)?;
        if dir_path.as_deref() != Some(cargo_project.working_directory()) {
            return None;
        }
        Some(Box::new(CargoProjectTestConfig {
            command_name: self.command_name().to_owned(),
            source_element: dir,
            cargo_project,
        }))
    }

    fn create_config_for_cargo_package(
        &self,
        db: &RoverDb,
        dir: FileId,
    ) -> Option<Box<dyn TestConfig>> {
        let dir_path = db.vfs().file(dir)?.path_as_path();
        let cargo_package = dir.find_cargo_package(db)?;
        if dir_path.as_deref() != Some(cargo_package.root_directory().as_path())
            || cargo_package.origin() != PackageOrigin::Workspace
        {
            return None;
        }
        Some(Box::new(CargoPackageTestConfig {
            command_name: self.command_name().to_owned(),
            source_element: dir,
            cargo_package,
        }))
    }

    fn create_config_for_doc_test(
        &self,
        db: &RoverDb,
        elements: &[PsiElementOrDirectory],
        climb_up: bool,
    ) -> Option<Box<dyn TestConfig>> {
        let mut suitable = elements
            .iter()
            .filter_map(|element| {
                let code_fence =
                    self.find_element::<PsiNode<RsDocCodeFence>>(db, element, climb_up)?;
                code_fence.containing_cargo_target(db)?;
                let ctx = code_fence.get_doctest_ctx(db)?;
                Some((code_fence, ctx))
            })
            .filter(|(code_fence, _)| self.is_suitable(db, &code_fence.upcast()));
        let (code_fence, ctx) = suitable.next()?;
        if suitable.next().is_some() {
            return None;
        }
        let target = code_fence.containing_cargo_target(db)?;
        let owner_path = config_path(ctx.owner.crate_relative_path(db).as_deref())?;

        Some(Box::new(DocTestConfig {
            command_name: self.command_name().to_owned(),
            owner_path,
            target,
            source_element: code_fence,
            ctx,
        }))
    }

    /// A configuration for the tests an item macro call expands to, e.g. the
    /// `#[test] fn`s of a `macro_rules!` test generator.
    fn create_config_for_macro_call(
        &self,
        db: &RoverDb,
        elements: &[PsiElementOrDirectory],
        climb_up: bool,
    ) -> Option<Box<dyn TestConfig>> {
        let [element] = elements else {
            return None;
        };
        let macro_call = self.find_element::<PsiNode<RsMacroCall>>(db, element, climb_up)?;
        if !is_item_macro_call(db, &macro_call) || !is_suitable_base(db, &macro_call.upcast()) {
            return None;
        }
        let tests = expanded_test_functions(db, &macro_call);
        let target = macro_call.containing_cargo_target(db)?;
        let paths = tests
            .iter()
            .map(|function| config_path(function.crate_relative_path(db).as_deref()))
            .collect::<Option<Vec<_>>>()?;
        if paths.is_empty() {
            return None;
        }
        let exact = !tests
            .iter()
            .any(|function| is_parameterized_test(db, function));
        let is_ignored = tests
            .iter()
            .all(|function| function.find_outer_attr(db, "ignore").is_some());
        Some(Box::new(MacroExpandedTestConfig {
            command_name: self.command_name().to_owned(),
            macro_name: macro_call.macro_name(db).to_string(),
            paths,
            exact,
            is_ignored,
            target,
            source_element: macro_call,
        }))
    }

    fn has_test_function(db: &RoverDb, mod_: &AnyRsMod) -> bool {
        mod_.process_expanded_items_except_impls_and_uses(db, |item| match item {
            AnyRsItemElement::Function(function) => function.is_test(db),
            AnyRsItemElement::ModItem(mod_item) => {
                Self::has_test_function(db, &AnyRsMod::ModItem(mod_item.clone()))
            }
            _ => false,
        })
    }
}

impl Default for CargoTestRunConfigurationProducer {
    fn default() -> CargoTestRunConfigurationProducer {
        CargoTestRunConfigurationProducer::new()
    }
}

impl CargoTestRunConfigurationProducerBase for CargoTestRunConfigurationProducer {
    fn command_name(&self) -> &str {
        "test"
    }

    fn test_config_providers(&self) -> &[TestConfigProvider<CargoTestRunConfigurationProducer>] {
        &self.test_config_providers
    }

    fn test_config_providers_mut(
        &mut self,
    ) -> &mut Vec<TestConfigProvider<CargoTestRunConfigurationProducer>> {
        &mut self.test_config_providers
    }

    fn is_suitable(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        if !is_suitable_base(db, element) {
            return false;
        }
        if let Some(mod_) = AnyRsMod::from_psi_node(element.clone()) {
            return Self::has_test_function(db, &mod_);
        }
        if let Some(function) = PsiNode::<RsFunction>::from_psi_node(element.clone()) {
            return function.is_test(db);
        }
        PsiNode::<RsDocCodeFence>::from_psi_node(element.clone()).is_some()
    }
}

/// Whether `macro_call` is in an item position of a module, where it may expand to tests.
pub fn is_item_macro_call(db: &RoverDb, macro_call: &PsiNode<RsMacroCall>) -> bool {
    macro_call
        .parent(db)
        .is_some_and(|parent| AnyRsMod::from_psi_node(parent).is_some())
}

/// The test functions `macro_call` expands to, nested macro calls expanded too.
pub fn expanded_test_functions(
    db: &RoverDb,
    macro_call: &PsiNode<RsMacroCall>,
) -> Vec<PsiNode<RsFunction>> {
    macro_call
        .expansion_flatten(db)
        .into_iter()
        .filter_map(|element| element.psi().cast::<RsFunction>())
        .filter(|function| function.is_test(db))
        .collect()
}

#[derive(Debug, Clone)]
struct MacroExpandedTestConfig {
    command_name: String,
    macro_name: String,
    paths: Vec<String>,
    exact: bool,
    is_ignored: bool,
    target: Target,
    source_element: PsiNode<RsMacroCall>,
}

impl TestConfig for MacroExpandedTestConfig {
    fn command_name(&self) -> &str {
        &self.command_name
    }

    fn path(&self) -> String {
        self.paths.join(" ")
    }

    fn filters(&self) -> Vec<String> {
        self.paths.clone()
    }

    fn exact(&self) -> bool {
        self.exact
    }

    fn targets(&self) -> Vec<Target> {
        vec![self.target.clone()]
    }

    fn configuration_name(&self, _db: &RoverDb) -> String {
        match self.paths.as_slice() {
            [path] => format!("{} {path}", self.command_name.capitalized()),
            _ => format!(
                "{} {}! ({} {})",
                self.command_name.capitalized(),
                self.macro_name,
                self.paths.len(),
                self.command_name.pluralize()
            ),
        }
    }

    fn source_element(&self) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Node(self.source_element.upcast())
    }

    fn is_ignored(&self) -> bool {
        self.is_ignored
    }
}

#[derive(Debug, Clone)]
struct CargoProjectTestConfig {
    command_name: String,
    source_element: FileId,
    cargo_project: Arc<CargoProject>,
}

impl TestConfig for CargoProjectTestConfig {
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
        Vec::new()
    }

    fn configuration_name(&self, _db: &RoverDb) -> String {
        format!("All {}", self.command_name.pluralize().capitalized())
    }

    fn source_element(&self) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Directory(self.source_element)
    }

    fn cargo_command_line(&self) -> CargoCommandLine {
        CargoCommandLine::new(&self.command_name, self.cargo_project.working_directory())
    }
}

#[derive(Debug, Clone)]
struct CargoPackageTestConfig {
    command_name: String,
    source_element: FileId,
    cargo_package: Package,
}

impl TestConfig for CargoPackageTestConfig {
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
        Vec::new()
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

    fn cargo_command_line(&self) -> CargoCommandLine {
        CargoCommandLine::for_package(&self.cargo_package, &self.command_name, Vec::new())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DocTestContext {
    pub owner: AnyRsQualifiedNamedElement,
    /// 1-based, as reported by Cargo.
    pub line_number: u32,
    pub is_ignored: bool,
}

impl DocTestContext {
    pub fn new(
        owner: AnyRsQualifiedNamedElement,
        line_number: u32,
        is_ignored: bool,
    ) -> DocTestContext {
        DocTestContext {
            owner,
            line_number,
            is_ignored,
        }
    }
}

/// If we encounter one of these attributes, it's probably a doctest. If we encounter
/// something else, it's probably a code block written in some other language.
/// <https://doc.rust-lang.org/rustdoc/write-documentation/documentation-tests.html>
const KNOWN_DOCTEST_ATTRIBUTES: &[&str] = &[
    "compile_fail",
    "ignore",
    "rust",
    "should_panic",
    "no_run",
    "test_harness",
    "allow_fail",
    "edition2015",
    "edition2018",
    "edition2021",
];

pub trait CargoTestRunConfigurationProducerExt {
    fn get_doctest_ctx(&self, db: &RoverDb) -> Option<DocTestContext>;
}

impl CargoTestRunConfigurationProducerExt for PsiNode<RsDocCodeFence> {
    fn get_doctest_ctx(&self, db: &RoverDb) -> Option<DocTestContext> {
        if !self.containing_crate(db).are_doctests_enabled() {
            return None;
        }
        if DoctestInfo::has_unbalanced_code_fences_before(db, &self.try_syntax_node(db)?) {
            return None;
        }

        let owner = self.containing_doc(db).owner(db)?;
        let owner = AnyRsQualifiedNamedElement::from_psi_node(owner.psi())?;

        let original = original_or_self(db, self);
        let line_index = db.line_index(original.file_id()?)?;
        let line_number = line_index.line_col(original.text_range().start())?.line + 1;

        let mut text = self
            .lang(db)
            .map(|lang| lang.text(db).trim().to_owned())
            .unwrap_or_default();
        // Ignore test line marker comments in tests
        if is_unit_test_mode()
            && let Some(index) = text.find("// -")
        {
            text = text[..index].trim().to_owned();
        }

        let tags: Vec<&str> = text
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .collect();
        if let Some(first) = tags.first()
            && !KNOWN_DOCTEST_ATTRIBUTES.contains(first)
        {
            return None;
        }

        let is_ignored = tags.contains(&"ignore");
        Some(DocTestContext::new(owner, line_number, is_ignored))
    }
}

/// The path of the crate root of `target` relative to its package, as it starts the names of
/// the doctests of the crate root module.
fn crate_root_path(target: &Target) -> String {
    let crate_root = target.crate_root();
    let package_root = target.pkg().content_root();
    crate_root
        .as_str()
        .strip_prefix(package_root.as_str())
        .map(|path| path.trim_start_matches('/').to_owned())
        .unwrap_or_else(|| crate_root.name().to_owned())
}

#[derive(Debug, Clone)]
struct DocTestConfig {
    command_name: String,
    owner_path: String,
    target: Target,
    source_element: PsiNode<RsDocCodeFence>,
    ctx: DocTestContext,
}

impl TestConfig for DocTestConfig {
    fn command_name(&self) -> &str {
        &self.command_name
    }

    /// Doctests are named `<file> - <owner path> (line <n>)`, e.g.
    /// `src/lib.rs - foo::bar (line 3)`. Rustdoc splits test filters on whitespace and the test
    /// harness matches any of the parts, so a filter naming the line of a doctest would select
    /// every doctest. The owner path selects the doctests of the owner, the path of the crate root
    /// those of a crate root module.
    fn path(&self) -> String {
        if self.owner_path.is_empty() {
            crate_root_path(&self.target)
        } else {
            self.owner_path.clone()
        }
    }

    /// Doctest names never equal a path.
    fn exact(&self) -> bool {
        false
    }

    fn targets(&self) -> Vec<Target> {
        vec![self.target.clone()]
    }

    fn configuration_name(&self, db: &RoverDb) -> String {
        let line_number = self.ctx.line_number;
        if !self.owner_path.is_empty() {
            return format!("Doctest of {} (line {line_number})", self.owner_path);
        }
        // The owner is a crate root library module
        let name = self
            .ctx
            .owner
            .containing_cargo_package(db)
            .map(|package| package.name().to_owned())
            .or_else(|| self.ctx.owner.containing_file(db)?.as_file()?.name(db))
            .unwrap_or_default();
        format!("Doctest of {name} (line {line_number})")
    }

    fn source_element(&self) -> PsiElementOrDirectory {
        PsiElementOrDirectory::Node(self.source_element.upcast())
    }

    fn is_ignored(&self) -> bool {
        self.ctx.is_ignored
    }

    fn is_doctest(&self) -> bool {
        true
    }
}
