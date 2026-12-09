//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoTestRunConfigurationProducer.kt

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::stdext::UtilsStrExt;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{Package, Target};
use rover_cargo::toolchain::CargoCommandLine;
use rover_core::doc::psi::RsDocCodeFence;
use rover_core::psi::element::{AnyRsMod, PsiNode, RsNode};
use rover_core::psi::ext::AnyRsQualifiedNamedElement;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsModDeclItem};

use super::cargo_test_run_configuration_producer_base::{
    CargoTestRunConfigurationProducerBase, PsiElementOrDirectory, TestConfig, TestConfigProvider,
    is_suitable_base,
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
        todo!()
    }

    fn create_config_for_cargo_package(
        &self,
        db: &RoverDb,
        dir: FileId,
    ) -> Option<Box<dyn TestConfig>> {
        todo!()
    }

    fn create_config_for_doc_test(
        &self,
        db: &RoverDb,
        elements: &[PsiElementOrDirectory],
        climb_up: bool,
    ) -> Option<Box<dyn TestConfig>> {
        todo!()
    }

    fn has_test_function(db: &RoverDb, mod_: &AnyRsMod) -> bool {
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
    }

    /// `cargo test` exact matching doesn't work with escaped spaces.
    fn exact(&self) -> bool {
        false
    }

    fn targets(&self) -> Vec<Target> {
        vec![self.target.clone()]
    }

    fn configuration_name(&self, db: &RoverDb) -> String {
        todo!()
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
