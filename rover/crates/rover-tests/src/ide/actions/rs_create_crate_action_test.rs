//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/actions/RsCreateCrateActionTest.kt

use rover_base::vfs::VfsPath;
use rover_ide::actions::rs_create_crate_action::RsCreateCrateAction;
use rover_ide::framework::refactoring::{
    CargoNewCrateData, CargoNewCrateSettings, CargoNewCrateUi,
};
use rover_test_harness::file_tree::file_tree;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;

use crate::runconfig::register_toolchain_tests;

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        "RsCreateCrateActionTest",
        &[
            (
                "test create with file context",
                test_create_with_file_context,
            ),
            ("test create binary crate", test_create_binary_crate),
            ("test create library crate", test_create_library_crate),
        ],
    );
}

/// `withMockCargoNewCrateUi`.
struct MockCargoNewCrateUi {
    settings: CargoNewCrateSettings,
}

impl CargoNewCrateUi for MockCargoNewCrateUi {
    fn select_cargo_crate_settings(
        &mut self,
        _data: CargoNewCrateData,
    ) -> Option<CargoNewCrateSettings> {
        Some(self.settings.clone())
    }
}

/// `createCrate(file, name, binary)`: `Rust.NewCargoCrate` on `file`.
fn create_crate(f: &mut ToolchainFixture, file: &VfsPath, name: &str, binary: bool) {
    let mut ui = MockCargoNewCrateUi {
        settings: CargoNewCrateSettings {
            binary,
            crate_name: name.to_owned(),
        },
    };
    RsCreateCrateAction
        .action_performed(f.db(), Some(file), &mut ui)
        .unwrap_or_else(|error| panic!("{error}"));
    f.fixture().update_macro_expansions();

    let src = if binary { "main" } else { "lib" };
    let main = f
        .cargo_project_directory()
        .join(&format!("{name}/src/{src}.rs"));
    assert!(
        f.vfs().find_file(&main).is_some(),
        "Source file was not found for crate {name}"
    );
    let pkg = f
        .cargo_projects()
        .find_package_for_file(&main)
        .unwrap_or_else(|| panic!("Package was not found for file {main}"));
    assert_eq!(1, pkg.targets().len());
}

fn create_project_scaffold(f: &ToolchainFixture) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []
        "#,
        );
        b.dir("src", |b| {
            b.rust(
                "main.rs",
                r#"
                fn main() {
                    println!("Hello, world!");
                }
            "#,
            );
        });
    });
    f.create(&tree);
}

fn test_create_with_file_context(f: &mut ToolchainFixture) {
    create_project_scaffold(f);
    let main = f.cargo_project_directory().join("Cargo.toml");
    assert!(
        f.vfs().find_file(&main).is_some(),
        "Main file was not found"
    );
    create_crate(f, &main, "crate1", true);
}

fn test_create_binary_crate(f: &mut ToolchainFixture) {
    create_project_scaffold(f);
    let dir = f.cargo_project_directory().clone();
    create_crate(f, &dir, "crate1", true);
}

fn test_create_library_crate(f: &mut ToolchainFixture) {
    create_project_scaffold(f);
    let dir = f.cargo_project_directory().clone();
    create_crate(f, &dir, "crate1", false);
}
