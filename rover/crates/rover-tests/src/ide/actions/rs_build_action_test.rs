//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/ide/actions/RsBuildActionTest.kt

use indexmap::IndexMap;
use rover_cargo::toolchain::{CargoCommandLine, EnvironmentVariablesData};
use rover_test_harness::file_tree::{FileTreeBuilder, file_tree};
use rover_test_harness::hooks::RunConfigurationProducerKind;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::runconfig::build::{CargoBuildFixture, success_result};

use crate::runconfig::register_build_tests;

const CLASS: &str = "RsBuildActionTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.support_deferred("src/test/kotlin/org/rustSlowTests/ide/actions/RsBuildActionTest.kt");
    register_build_tests(
        runner,
        CLASS,
        &[
            ("test build first action", test_build_first_action),
            ("test build second action", test_build_second_action),
            ("test build all action", test_build_all_action),
            (
                "test build does not use root privileges",
                test_build_does_not_use_root_privileges,
            ),
            (
                "test build does not use redirect input",
                test_build_does_not_use_redirect_input,
            ),
        ],
    );
}

const BUILD_RUNNING: &str = "Build running...";
const BUILD_TITLE: &str = "Run Cargo Command";
const BUILD_SUCCESSFUL: &str = "Build successful";

fn build_variables() -> EnvironmentVariablesData {
    EnvironmentVariablesData::create(
        IndexMap::from([
            ("CARGO_TERM_PROGRESS_WHEN".to_owned(), "always".to_owned()),
            ("CARGO_TERM_PROGRESS_WIDTH".to_owned(), "1000".to_owned()),
        ]),
        true,
    )
}

fn workspace_manifest(it: &mut FileTreeBuilder) {
    it.toml(
        "Cargo.toml",
        r#"
            [workspace]
            members = [
                "first",
                "second",
            ]
        "#,
    );
}

/// A binary package `name` of the workspace whose `main.rs` is `main`.
fn bin_package(it: &mut FileTreeBuilder, name: &str, main: &str) {
    it.dir(name, |it| {
        it.toml(
            "Cargo.toml",
            &format!(
                r#"
                    [package]
                    name = "{name}"
                    version = "0.1.0"
                    authors = []
                "#
            ),
        );
        it.dir("src", |it| {
            it.rust("main.rs", main);
        });
    });
}

fn foo_package(it: &mut FileTreeBuilder) {
    it.toml(
        "Cargo.toml",
        r#"
            [package]
            name = "foo"
            version = "0.1.0"
            authors = []
        "#,
    );
    it.dir("src", |it| {
        it.rust(
            "main.rs",
            r#"
            fn main() {/*caret*/}
        "#,
        );
    });
}

/// The command line `cargo build` with `arguments` the build action is expected to run.
fn expected_build_command_line(actual: &CargoCommandLine, arguments: &[&str]) -> CargoCommandLine {
    CargoCommandLine {
        environment_variables: build_variables(),
        ..CargoCommandLine::with_arguments(
            "build",
            actual.working_directory.clone(),
            arguments.iter().map(|&it| it.to_owned()).collect(),
        )
    }
}

fn last_build_command_line(fixture: &CargoBuildFixture) -> CargoCommandLine {
    fixture
        .last_build_command_line()
        .cloned()
        .expect("no build was started")
}

/// Checks that a single package `name` was compiled successfully.
fn check_single_package_events(fixture: &CargoBuildFixture, name: &str) {
    let compiling = format!("Compiling {name} v0.1.0");
    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        it.event_tree(|it| {
            it.start_event(&compiling);
            it.finish_event(&compiling, success_result());
        });
        it.finish_build_event(BUILD_SUCCESSFUL, success_result());
    });
}

fn test_build_first_action(fixture: &mut CargoBuildFixture) {
    let test_project = fixture.create(&file_tree(|it| {
        workspace_manifest(it);
        bin_package(
            it,
            "first",
            r#"
            fn main() {/*caret*/}
        "#,
        );
        bin_package(
            it,
            "second",
            r#"
            fn main() {}
        "#,
        );
    }));

    set_up_selected_configuration_from_context(
        fixture,
        test_project.file_with_caret(),
        false,
        None,
    );
    fixture.perform_build_action();

    let actual_command_line = last_build_command_line(fixture);
    let expected_command_line = expected_build_command_line(
        &actual_command_line,
        &[
            "--message-format=json-diagnostic-rendered-ansi",
            "--package",
            "first",
            "--bin",
            "first",
        ],
    );
    assert_eq!(expected_command_line, actual_command_line);

    check_single_package_events(fixture, "first");
}

fn test_build_second_action(fixture: &mut CargoBuildFixture) {
    let test_project = fixture.create(&file_tree(|it| {
        workspace_manifest(it);
        bin_package(
            it,
            "first",
            r#"
            fn main() {}
        "#,
        );
        bin_package(
            it,
            "second",
            r#"
            fn main() {/*caret*/}
        "#,
        );
    }));

    set_up_selected_configuration_from_context(
        fixture,
        test_project.file_with_caret(),
        false,
        None,
    );
    fixture.perform_build_action();

    let actual_command_line = last_build_command_line(fixture);
    let expected_command_line = expected_build_command_line(
        &actual_command_line,
        &[
            "--message-format=json-diagnostic-rendered-ansi",
            "--package",
            "second",
            "--bin",
            "second",
        ],
    );
    assert_eq!(expected_command_line, actual_command_line);

    check_single_package_events(fixture, "second");
}

fn test_build_all_action(fixture: &mut CargoBuildFixture) {
    fixture.create(&file_tree(|it| {
        workspace_manifest(it);
        it.dir("first", |it| {
            it.toml(
                "Cargo.toml",
                r#"
                    [package]
                    name = "first"
                    version = "0.1.0"
                    authors = []
                "#,
            );
            it.dir("src", |it| {
                it.rust(
                    "lib.rs",
                    r#"
                    fn _foo() {}
                "#,
                );
            });
        });
        it.dir("second", |it| {
            it.toml(
                "Cargo.toml",
                r#"
                    [package]
                    name = "second"
                    version = "0.1.0"
                    authors = []

                    [dependencies]
                    first = { path = "../first" }
                "#,
            );
            it.dir("src", |it| {
                it.rust(
                    "main.rs",
                    r#"
                    fn main() {}
                "#,
                );
            });
        });
    }));

    fixture.perform_build_action();

    let actual_command_line = last_build_command_line(fixture);
    let expected_command_line = expected_build_command_line(
        &actual_command_line,
        &[
            "--message-format=json-diagnostic-rendered-ansi",
            "--all",
            "--all-targets",
        ],
    );
    assert_eq!(expected_command_line, actual_command_line);

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        it.unordered(|it| {
            for name in ["first", "second"] {
                let compiling = format!("Compiling {name} v0.1.0");
                it.event_tree(|it| {
                    it.start_event(&compiling);
                    it.finish_event(&compiling, success_result());
                });
            }
        });
        it.finish_build_event(BUILD_SUCCESSFUL, success_result());
    });
}

fn test_build_does_not_use_root_privileges(fixture: &mut CargoBuildFixture) {
    let test_project = fixture.create(&file_tree(foo_package));

    set_up_selected_configuration_from_context(fixture, test_project.file_with_caret(), true, None);
    fixture.perform_build_action();

    let actual_command_line = last_build_command_line(fixture);
    assert!(!actual_command_line.with_sudo);
}

fn test_build_does_not_use_redirect_input(fixture: &mut CargoBuildFixture) {
    let test_project = fixture.create(&file_tree(foo_package));

    set_up_selected_configuration_from_context(
        fixture,
        test_project.file_with_caret(),
        false,
        Some("dummy.txt"),
    );
    fixture.perform_build_action();

    let actual_command_line = last_build_command_line(fixture);
    assert_eq!(None, actual_command_line.redirect_input_from);
}

/// Selects the configuration `CompositeCargoRunConfigurationProducer` creates at the caret of
/// `file_with_caret`.
fn set_up_selected_configuration_from_context(
    fixture: &mut CargoBuildFixture,
    file_with_caret: &str,
    with_sudo: bool,
    redirect_input_from: Option<&str>,
) {
    fixture.configure_from_temp_project_file(file_with_caret);
    let mut configuration = fixture
        .create_run_configuration_from_context(RunConfigurationProducerKind::Composite, None);
    configuration.with_sudo = with_sudo;
    configuration.set_redirect_input(redirect_input_from.is_some());
    configuration.set_redirect_input_path(redirect_input_from.map(str::to_owned));
    fixture.set_selected_configuration(Some(configuration));
}
