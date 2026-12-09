//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/toolchain/CargoProjectGenerationTest.kt

use rover_base::cancel::CancellationSource;
use rover_cargo::toolchain::tools::{Cargo, CargoExt};
use rover_db::Change;
use rover_ide::new_project::rs_project_template::{RsProjectTemplate, RsProjectTemplateKind};
use rover_ide::new_project::utils::UtilsExt;
use rover_test_harness::file_tree::{FileTreeBuilder, file_tree};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::{ToolchainFixture, toolchain};

use crate::runconfig::register_toolchain_tests;

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        "CargoProjectGenerationTest",
        &[
            (
                "test binary project generation",
                test_binary_project_generation,
            ),
            (
                "test library project generation",
                test_library_project_generation,
            ),
            (
                "test proc macro project generation",
                test_proc_macro_project_generation,
            ),
            (
                "test wasm-pack project generation",
                test_wasm_pack_project_generation,
            ),
            ("test cargo init with git", test_cargo_init_with_git),
            ("test cargo init without git", test_cargo_init_without_git),
        ],
    );
}

fn cargo() -> Cargo {
    toolchain()
        .expect("a toolchain test has a toolchain")
        .cargo()
}

/// `fullyRefreshDirectory(myFixture.baseDir)`.
fn refresh_base_dir(f: &ToolchainFixture) {
    let mut change = Change::new();
    change.reload_file(f.cargo_project_directory().clone());
    f.db()
        .apply_change(change)
        .unwrap_or_else(|error| panic!("cannot refresh the project directory: {error}"));
}

fn check_template(
    f: &mut ToolchainFixture,
    template: RsProjectTemplate,
    builder: impl FnOnce(&mut FileTreeBuilder),
) {
    let file_tree = file_tree(builder);
    let cargo = cargo();
    if matches!(template.kind, RsProjectTemplateKind::Custom(_))
        && cargo.check_need_install_cargo_generate()
    {
        eprintln!(
            "SKIP \"{}\": cargo-generate is not installed",
            f.fixture().test_base().name().unwrap_or_default()
        );
        return;
    }
    let source = CancellationSource::new();
    cargo
        .make_project(
            &**f.fixture().cargo_projects().service(),
            &source.token(),
            &f.local_path(""),
            "foo",
            &template,
            None,
        )
        .unwrap_or_else(|error| panic!("{error}"));
    refresh_base_dir(f);
    file_tree.assert_contains(f.db(), f.cargo_project_directory());
}

fn test_binary_project_generation(f: &mut ToolchainFixture) {
    check_template(f, RsProjectTemplate::cargo_binary_template(), |b| {
        b.dir("src", |b| {
            b.file("main.rs", None);
        });
        b.file("Cargo.toml", None);
    });
}

fn test_library_project_generation(f: &mut ToolchainFixture) {
    check_template(f, RsProjectTemplate::cargo_library_template(), |b| {
        b.dir("src", |b| {
            b.file("lib.rs", None);
        });
        b.file("Cargo.toml", None);
    });
}

fn test_proc_macro_project_generation(f: &mut ToolchainFixture) {
    check_template(f, RsProjectTemplate::proc_macro_template(), |b| {
        b.dir("src", |b| {
            b.file("lib.rs", None);
        });
        b.file("Cargo.toml", None);
    });
}

fn test_wasm_pack_project_generation(f: &mut ToolchainFixture) {
    check_template(f, RsProjectTemplate::wasm_pack_template(), |b| {
        b.dir(".cargo", |b| {
            b.file(
                "config.toml",
                Some(
                    r#"
                [build]
                target = "wasm32-unknown-unknown"
            "#,
                ),
            );
        });
        b.dir("src", |b| {
            b.file("lib.rs", None);
            b.file("utils.rs", None);
        });
        b.file("Cargo.toml", None);
    });
}

fn cargo_init(f: &ToolchainFixture, vcs: &str) {
    let source = CancellationSource::new();
    cargo()
        .init(
            &**f.fixture().cargo_projects().service(),
            &source.token(),
            &f.local_path(""),
            "foo",
            false,
            Some(vcs),
        )
        .unwrap_or_else(|error| panic!("{error}"));
    refresh_base_dir(f);
}

/// `myFixture.baseDir.findFileByRelativePath(path) != null`.
fn exists(f: &ToolchainFixture, path: &str) -> bool {
    f.vfs()
        .find_file(&f.cargo_project_directory().join(path))
        .is_some()
}

fn test_cargo_init_with_git(f: &mut ToolchainFixture) {
    cargo_init(f, "git");
    for path in [".gitignore", ".git"] {
        assert!(exists(f, path), "Generated project should contain {path}");
    }
}

fn test_cargo_init_without_git(f: &mut ToolchainFixture) {
    cargo_init(f, "none");
    for path in [".gitignore", ".git"] {
        assert!(
            !exists(f, path),
            "Generated project shouldn't contain {path}"
        );
    }
}
