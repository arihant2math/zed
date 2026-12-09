//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/producers/RunConfigurationProducerTestBase.kt
//!
//! The configurations run configuration producers create for an element, a file or a
//! directory of a Cargo package with given targets, compared with `.xml` golden files.

use camino::Utf8PathBuf;
use indexmap::IndexMap;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_base::vfs::VfsPath;
use rover_cargo::cargo::{CargoConfig, CfgOptions};
use rover_cargo::project::model::impl_::default_edition_for_tests;
use rover_cargo::project::workspace::{
    CargoWorkspace, CargoWorkspaceData, CargoWorkspaceDataPackage, CargoWorkspaceDataTarget,
    LibKind, LibKinds, PackageOrigin, TargetKind,
};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::fixture::TestFixture;
use crate::golden::{GoldenCase, GoldenDir, dirs};
use crate::harness::RunConfigurationProducerTestBase;
use crate::hooks::{
    ProducerContext, RunConfigurationContext, RunConfigurationProducerKind, expect_hook,
};

const HELLO_WORLD: &str = r#"fn main() { println!("Hello, World!") }"#;
const SIMPLE_TEST: &str = "#[test] fn test_simple() { assert_eq!(2 + 2, 5) }";
const SIMPLE_BENCH: &str = "#[bench] fn bench_simple() {}";
const HELLO: &str = r#"pub fn hello() -> String { return "Hello, World!".to_string(); }"#;

struct ProjectFile {
    path: String,
    code: String,
    caret_offset: Option<TextSize>,
}

/// `TestProjectBuilder`: the files and targets of the package `test-package`.
#[derive(Default)]
pub struct TestProjectBuilder {
    files: Vec<ProjectFile>,
    targets: Vec<(String, usize, TargetKind)>,
    to_open: Option<usize>,
}

impl TestProjectBuilder {
    /// `bin(name, path, code)`, `helloWorld` without `code`.
    pub fn bin(&mut self, name: &str, path: &str, code: Option<&str>) -> &mut Self {
        self.add_target(name, TargetKind::Bin, path, code.unwrap_or(HELLO_WORLD))
    }

    pub fn example(&mut self, name: &str, path: &str, code: Option<&str>) -> &mut Self {
        self.add_target(
            name,
            TargetKind::ExampleBin,
            path,
            code.unwrap_or(HELLO_WORLD),
        )
    }

    pub fn test(&mut self, name: &str, path: &str, code: Option<&str>) -> &mut Self {
        self.add_target(name, TargetKind::Test, path, code.unwrap_or(SIMPLE_TEST))
    }

    pub fn bench(&mut self, name: &str, path: &str, code: Option<&str>) -> &mut Self {
        self.add_target(name, TargetKind::Bench, path, code.unwrap_or(SIMPLE_BENCH))
    }

    pub fn lib(&mut self, name: &str, path: &str, code: Option<&str>) -> &mut Self {
        let kind = TargetKind::Lib(LibKinds::of(&[LibKind::Lib]));
        self.add_target(name, kind, path, code.unwrap_or(HELLO))
    }

    pub fn file(&mut self, path: &str, code: &str) -> &mut Self {
        self.add_file(path, code);
        self
    }

    /// Opens the last added file in the editor, with the caret at its `/*caret*/` marker.
    pub fn open(&mut self) -> &mut Self {
        assert!(self.to_open.is_none(), "a file is already opened");
        self.to_open = Some(self.files.len() - 1);
        self
    }

    fn add_target(&mut self, name: &str, kind: TargetKind, path: &str, code: &str) -> &mut Self {
        let file = self.add_file(path, code);
        self.targets.push((name.to_owned(), file, kind));
        self
    }

    fn add_file(&mut self, path: &str, code: &str) -> usize {
        let caret_offset = code.find("/*caret*/").map(|it| TextSize::new(it as u32));
        self.files.push(ProjectFile {
            path: path.to_owned(),
            code: code.replace("/*caret*/", ""),
            caret_offset,
        });
        self.files.len() - 1
    }

    fn build(&self, fixture: &mut TestFixture) {
        fixture.write_file(
            "Cargo.toml",
            "\n                [project]\n                name = \"test\"\n                version = 0.0.1\n            ",
        );
        for file in &self.files {
            fixture.write_file(&file.path, &file.code);
        }
        if let Some(index) = self.to_open {
            let file = &self.files[index];
            fixture.open_file_in_editor(&file.path);
            if let Some(offset) = file.caret_offset {
                fixture.editor_mut().move_caret_to_offset(offset);
            }
        }
        let root = fixture.project_dir().clone();
        let content_root = root.url();
        let package = CargoWorkspaceDataPackage {
            id: "test-package 0.0.1".to_owned(),
            content_root_url: content_root.clone(),
            name: "test-package".to_owned(),
            version: "0.0.1".to_owned(),
            targets: self
                .targets
                .iter()
                .map(|(name, file, kind)| CargoWorkspaceDataTarget {
                    crate_root_url: fixture.path(&self.files[*file].path).url(),
                    name: name.clone(),
                    kind: kind.clone(),
                    edition: default_edition_for_tests(),
                    doctest: true,
                    required_features: Vec::new(),
                })
                .collect(),
            source: None,
            origin: PackageOrigin::Workspace,
            edition: default_edition_for_tests(),
            features: IndexMap::new(),
            enabled_features: FxHashSet::default(),
            cfg_options: Some(CfgOptions::empty()),
            env: FxHashMap::default(),
            out_dir_url: None,
            proc_macro_artifact: None,
        };
        let data = CargoWorkspaceData {
            packages: vec![package],
            dependencies: FxHashMap::default(),
            raw_dependencies: FxHashMap::default(),
            workspace_root_url: Some(content_root),
        };
        let workspace = CargoWorkspace::deserialize(
            Utf8PathBuf::from("/my-crate/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        );
        fixture
            .cargo_projects()
            .create_test_project(&root, workspace, None);
    }
}

/// An element `doTestRemembersContext` creates a configuration for.
#[derive(Debug, Clone, Copy)]
pub enum ProducerElement {
    /// The leaf element at an offset of the opened file.
    At(TextSize),
    /// A file.
    File(FileId),
}

/// The fixture of a `RunConfigurationProducerTestBase` test.
pub struct ProducerFixture<'a> {
    pub fixture: &'a mut TestFixture,
    case: GoldenCase,
    template: serde_json::Value,
}

impl ProducerFixture<'_> {
    /// `testProject { ... }`.
    pub fn test_project(&mut self, description: impl FnOnce(&mut TestProjectBuilder)) {
        let mut builder = TestProjectBuilder::default();
        description(&mut builder);
        builder.build(self.fixture);
    }

    /// `modifyTemplateConfiguration { ... }` with the values of the Kotlin properties of
    /// `CargoCommandConfiguration` it sets.
    pub fn modify_template_configuration(&mut self, values: serde_json::Value) {
        let serde_json::Value::Object(values) = values else {
            panic!("the template values are not an object");
        };
        let template = self
            .template
            .as_object_mut()
            .expect("invariant: the template is an object");
        template.extend(values);
    }

    /// `checkOnLeaf()`.
    #[track_caller]
    pub fn check_on_leaf(&self) {
        self.check_on_element(None);
    }

    /// `checkOnElement<T>()` for the PSI class `T`, the leaf element for `None`.
    #[track_caller]
    pub fn check_on_element(&self, ancestor: Option<&str>) {
        self.check(ProducerContext::Element {
            file: self.fixture.file_id(),
            offset: self.fixture.caret_offset(),
            ancestor,
        });
    }

    /// `checkOnTopLevel<T>()`.
    #[track_caller]
    pub fn check_on_top_level(&self, ancestor: &str) {
        self.check_on_element(Some(ancestor));
        self.check_on_element(None);
    }

    /// `checkOnFiles(files)`.
    #[track_caller]
    pub fn check_on_files(&self, files: &[VfsPath]) {
        self.check(ProducerContext::Files {
            editor: self.fixture.editor(),
            files,
        });
    }

    #[track_caller]
    fn check(&self, context: ProducerContext<'_>) {
        let xml = expect_hook(self.fixture.hooks().run_configurations_for(
            self.fixture.db(),
            context,
            &self.template,
        ));
        self.case.assert_matches("xml", &xml);
    }

    /// `myFixture.file`.
    pub fn file(&self) -> VfsPath {
        self.fixture.file_path()
    }

    /// `myFixture.file.containingDirectory`.
    pub fn containing_directory(&self) -> VfsPath {
        self.file()
            .parent()
            .expect("the opened file has a directory")
    }

    /// `myFixture.findElementByText(text, PsiElement::class.java)`.
    #[track_caller]
    pub fn find_element_by_text(&self, text: &str) -> ProducerElement {
        let offset = self
            .fixture
            .file_text()
            .find(text)
            .unwrap_or_else(|| panic!("no `{text}` in the opened file"));
        ProducerElement::At(TextSize::new(offset as u32))
    }

    /// `doTestRemembersContext(producer, ctx1, ctx2)`: the configurations the producer creates
    /// for two contexts know which context they come from.
    #[track_caller]
    pub fn do_test_remembers_context(
        &mut self,
        producer: RunConfigurationProducerKind,
        ctx1: ProducerElement,
        ctx2: ProducerElement,
    ) {
        let contexts = [ctx1, ctx2];
        let configurations: Vec<_> = contexts
            .iter()
            .map(|&element| {
                self.with_context(element, |fixture, context| {
                    expect_hook(fixture.hooks().run_configuration_from_context(
                        fixture.db(),
                        context,
                        producer,
                    ))
                    .expect("a configuration from the context")
                })
            })
            .collect();
        for i in 0..2 {
            let is_from = |this: &mut Self, element: ProducerElement| {
                this.with_context(element, |fixture, context| {
                    expect_hook(fixture.hooks().is_configuration_from_context(
                        fixture.db(),
                        &configurations[i],
                        context,
                        producer,
                    ))
                })
            };
            assert!(
                is_from(self, contexts[i]),
                "Configuration created from context does not believe it"
            );
            assert!(
                !is_from(self, contexts[1 - i]),
                "Configuration wrongly believes it is from another context"
            );
        }
    }

    fn with_context<R>(
        &mut self,
        element: ProducerElement,
        f: impl FnOnce(&TestFixture, RunConfigurationContext<'_>) -> R,
    ) -> R {
        match element {
            ProducerElement::At(offset) => {
                self.fixture.editor_mut().move_caret_to_offset(offset);
                let fixture = &*self.fixture;
                f(fixture, RunConfigurationContext::Caret(fixture.editor()))
            }
            ProducerElement::File(file) => f(self.fixture, RunConfigurationContext::Location(file)),
        }
    }
}

impl RunConfigurationProducerTestBase {
    /// Runs `body` on a fixture whose configurations are compared with `<test name>.xml`.
    #[track_caller]
    pub fn run_producer_test(&self, test_name: &str, body: impl Fn(&mut ProducerFixture<'_>)) {
        let case = GoldenDir::new(dirs::RUN_CONFIGURATION_PRODUCERS).case(test_name);
        self.base.run(|fixture| {
            body(&mut ProducerFixture {
                fixture,
                case: case.clone(),
                template: serde_json::json!({}),
            });
        });
    }
}
