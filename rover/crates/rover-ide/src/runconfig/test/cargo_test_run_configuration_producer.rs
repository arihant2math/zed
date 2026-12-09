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
    AnyRsItemElement, AnyRsQualifiedNamedElement, RsElementExt as _, RsElementFileIdExt as _,
    RsFunctionExt as _, RsItemsOwnerExt as _, RsQualifiedNamedElement as _,
};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsModDeclItem};

use super::cargo_test_run_configuration_producer_base::{
    CargoTestRunConfigurationProducerBase, PsiElementOrDirectory, TestConfig, TestConfigProvider,
    config_path, is_suitable_base,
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

    /// `cargo test` uses a regex for matching the test names. Doctests contain spaces in their
    /// name (e.g. `foo::bar (line X)`), so spaces are escaped to make the test lookup work.
    fn path(&self) -> String {
        let mut path = String::new();
        if !self.owner_path.is_empty() {
            path.push_str(&self.owner_path);
            path.push_str("\\ ");
        }
        path.push_str(&format!("(line\\ {})", self.ctx.line_number));
        path
    }

    /// `cargo test` exact matching doesn't work with escaped spaces.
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
