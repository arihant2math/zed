//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/buildtool/CargoBuildManagerTest.kt

use rover_ide::runconfig::buildtool::{EventResult, MessageEventKind};
use rover_test_harness::file_tree::file_tree;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::runconfig::build::{
    CargoBuildFixture, EventTreeBuilder, ExpectedBuildResult, failure_result, success_result,
};

use super::register_build_tests;

const CLASS: &str = "CargoBuildManagerTest";

pub fn register(runner: &mut CorpusRunner) {
    register_build_tests(
        runner,
        CLASS,
        &[
            ("test build successful", test_build_successful),
            (
                "test build successful with warning",
                test_build_successful_with_warning,
            ),
            ("test build failed", test_build_failed),
            (
                "test build failed (multiple errors)",
                test_build_failed_multiple_errors,
            ),
            ("test build canceled", test_build_canceled),
            (
                "test build errors in multiple files",
                test_build_errors_in_multiple_files,
            ),
            (
                "test build lib successful bin successful",
                test_build_lib_successful_bin_successful,
            ),
            (
                "test build lib successful bin failed",
                test_build_lib_successful_bin_failed,
            ),
            (
                "test build lib failed bin skipped",
                test_build_lib_failed_bin_skipped,
            ),
            (
                "test build multiple packages first successful second successful",
                test_build_multiple_packages_first_successful_second_successful,
            ),
            (
                "test build multiple packages first successful second failed",
                test_build_multiple_packages_first_successful_second_failed,
            ),
            (
                "test build multiple packages first failed second skipped",
                test_build_multiple_packages_first_failed_second_skipped,
            ),
            (
                "test check successful with warning",
                test_check_successful_with_warning,
            ),
            (
                "test check (clippy) successful with warning",
                test_check_clippy_successful_with_warning,
            ),
        ],
    );
}

const BUILD_RUNNING: &str = "Build running...";
const BUILD_TITLE: &str = "Run Cargo Command";

/// A package `project` with the files of `src`.
fn create_project(fixture: &CargoBuildFixture, src: &[(&str, &str)]) {
    fixture.create(&file_tree(|it| {
        it.toml(
            "Cargo.toml",
            r#"
                [package]
                name = "project"
                version = "0.1.0"
                authors = []
            "#,
        );
        it.dir("src", |it| {
            for (name, text) in src {
                it.rust(name, text);
            }
        });
    }));
}

/// A workspace of the packages `first` and `second`, `second` depending on `first`.
fn create_workspace(fixture: &CargoBuildFixture, first_lib: &str, second_lib: &str) {
    fixture.create(&file_tree(|it| {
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
                it.rust("lib.rs", first_lib);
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
                it.rust("lib.rs", second_lib);
            });
        });
    }));
}

/// The events of compiling one package: its start, its messages and its finish.
fn compiling(
    builder: &mut EventTreeBuilder<'_>,
    title: &str,
    messages: &[(&str, MessageEventKind)],
    result: EventResult,
) {
    builder.event_tree(|it| {
        it.start_event(title);
        for &(message, kind) in messages {
            it.message_event(message, kind);
        }
        it.finish_event(title, result);
    });
}

fn failed(errors: i32) -> ExpectedBuildResult<'static> {
    ExpectedBuildResult {
        message: "Build failed",
        errors,
        warnings: 0,
        succeeded: false,
        canceled: false,
    }
}

fn test_build_successful(fixture: &mut CargoBuildFixture) {
    create_project(fixture, &[("main.rs", "fn main() {}")]);
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, ExpectedBuildResult::default());

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(it, "Compiling project v0.1.0", &[], success_result());
        it.finish_build_event("Build successful", success_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project(bin)",
    ]);
}

const UNNECESSARY_PARENTHESES: &str = r#"
    pub fn foo() {
        if (1 > 2) {
            println!("Hello!");
        }
    }
"#;

fn test_build_successful_with_warning(fixture: &mut CargoBuildFixture) {
    create_project(fixture, &[("lib.rs", UNNECESSARY_PARENTHESES)]);
    let build_result = fixture.build();

    CargoBuildFixture::check_result(
        &build_result,
        ExpectedBuildResult {
            warnings: 1,
            ..ExpectedBuildResult::default()
        },
    );

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Compiling project v0.1.0",
            &[(
                "Unnecessary parentheses around `if` condition",
                MessageEventKind::Warning,
            )],
            success_result(),
        );
        it.finish_build_event("Build successful", success_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
    ]);
}

fn test_build_failed(fixture: &mut CargoBuildFixture) {
    create_project(fixture, &[("lib.rs", "fn foo() { 0 }")]);
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, failed(1));

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Compiling project v0.1.0",
            &[("Mismatched types", MessageEventKind::Error)],
            failure_result(),
        );
        it.finish_build_event("Build failed", failure_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
    ]);
}

fn test_build_failed_multiple_errors(fixture: &mut CargoBuildFixture) {
    create_project(
        fixture,
        &[(
            "lib.rs",
            r#"
                fn foo() {
                    1 + "1";
                    2 + "2";
                    3 + "3";
                }
            "#,
        )],
    );
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, failed(3));

    let cannot_add = ("Cannot add `&str` to `{integer}`", MessageEventKind::Error);
    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Compiling project v0.1.0",
            &[cannot_add, cannot_add, cannot_add],
            failure_result(),
        );
        it.finish_build_event("Build failed", failure_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
    ]);
}

fn test_build_canceled(fixture: &mut CargoBuildFixture) {
    create_project(fixture, &[("lib.rs", "fn _foo() {}")]);
    fixture.mock_progress_indicator().cancel();
    let build_result = fixture.build();

    CargoBuildFixture::check_result(
        &build_result,
        ExpectedBuildResult {
            message: "Build canceled",
            errors: 0,
            warnings: 0,
            succeeded: false,
            canceled: true,
        },
    );

    fixture.check_events(|_| {});

    fixture
        .check_progress_indicator(&["Building...", "Waiting for the current build to finish..."]);
}

fn test_build_errors_in_multiple_files(fixture: &mut CargoBuildFixture) {
    create_project(
        fixture,
        &[
            ("foo.rs", "fn foo() { 0 }"),
            ("bar.rs", "fn bar() { 0 }"),
            (
                "lib.rs",
                r#"
                    mod foo;
                    mod bar;
                "#,
            ),
        ],
    );
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, failed(2));

    let mismatched_types = ("Mismatched types", MessageEventKind::Error);
    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Compiling project v0.1.0",
            &[mismatched_types, mismatched_types],
            failure_result(),
        );
        it.finish_build_event("Build failed", failure_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
    ]);
}

fn test_build_lib_successful_bin_successful(fixture: &mut CargoBuildFixture) {
    create_project(
        fixture,
        &[("lib.rs", "fn _foo() {}"), ("main.rs", "fn main() {}")],
    );
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, ExpectedBuildResult::default());

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(it, "Compiling project v0.1.0", &[], success_result());
        it.finish_build_event("Build successful", success_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
        "Building... project(bin)",
    ]);
}

fn test_build_lib_successful_bin_failed(fixture: &mut CargoBuildFixture) {
    create_project(
        fixture,
        &[("lib.rs", "fn _foo() {}"), ("main.rs", "fn main() { 0 }")],
    );
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, failed(1));

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Compiling project v0.1.0",
            &[("Mismatched types", MessageEventKind::Error)],
            failure_result(),
        );
        it.finish_build_event("Build failed", failure_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
        "Building... project(bin)",
    ]);
}

fn test_build_lib_failed_bin_skipped(fixture: &mut CargoBuildFixture) {
    create_project(
        fixture,
        &[("lib.rs", "fn foo() { 0 }"), ("main.rs", "fn main() { 0 }")],
    );
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, failed(1));

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Compiling project v0.1.0",
            &[("Mismatched types", MessageEventKind::Error)],
            failure_result(),
        );
        it.finish_build_event("Build failed", failure_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
    ]);
}

fn test_build_multiple_packages_first_successful_second_successful(
    fixture: &mut CargoBuildFixture,
) {
    create_workspace(fixture, "fn _foo() {}", "fn _bar() {}");
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, ExpectedBuildResult::default());

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        it.unordered(|it| {
            compiling(it, "Compiling first v0.1.0", &[], success_result());
            compiling(it, "Compiling second v0.1.0", &[], success_result());
        });
        it.finish_build_event("Build successful", success_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... first",
        "Building... first, second",
        "Building... second",
    ]);
}

fn test_build_multiple_packages_first_successful_second_failed(fixture: &mut CargoBuildFixture) {
    create_workspace(fixture, "fn _foo() {}", "fn _bar() { 0 }");
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, failed(1));

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(it, "Compiling first v0.1.0", &[], success_result());
        compiling(
            it,
            "Compiling second v0.1.0",
            &[("Mismatched types", MessageEventKind::Error)],
            failure_result(),
        );
        it.finish_build_event("Build failed", failure_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... first",
        "Building... first, second",
        "Building... second",
    ]);
}

fn test_build_multiple_packages_first_failed_second_skipped(fixture: &mut CargoBuildFixture) {
    create_workspace(fixture, "fn foo() { 0 }", "fn _bar() { 0 }");
    let build_result = fixture.build();

    CargoBuildFixture::check_result(&build_result, failed(1));

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Compiling first v0.1.0",
            &[("Mismatched types", MessageEventKind::Error)],
            failure_result(),
        );
        it.finish_build_event("Build failed", failure_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... first",
    ]);
}

fn test_check_successful_with_warning(fixture: &mut CargoBuildFixture) {
    create_project(fixture, &[("lib.rs", UNNECESSARY_PARENTHESES)]);
    let build_result = fixture.build_project_with("check");

    CargoBuildFixture::check_result(
        &build_result,
        ExpectedBuildResult {
            warnings: 1,
            ..ExpectedBuildResult::default()
        },
    );

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Checking project v0.1.0",
            &[(
                "Unnecessary parentheses around `if` condition",
                MessageEventKind::Warning,
            )],
            success_result(),
        );
        it.finish_build_event("Build successful", success_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
    ]);
}

fn test_check_clippy_successful_with_warning(fixture: &mut CargoBuildFixture) {
    create_project(fixture, &[("lib.rs", "fn _foo<'a>() {}")]);
    let build_result = fixture.build_project_with("clippy");

    CargoBuildFixture::check_result(
        &build_result,
        ExpectedBuildResult {
            warnings: 1,
            ..ExpectedBuildResult::default()
        },
    );

    fixture.check_events(|it| {
        it.start_build_event(BUILD_RUNNING, BUILD_TITLE);
        compiling(
            it,
            "Checking project v0.1.0",
            &[(
                "This lifetime isn't used in the function definition",
                MessageEventKind::Warning,
            )],
            success_result(),
        );
        it.finish_build_event("Build successful", success_result());
    });

    fixture.check_progress_indicator(&[
        "Building...",
        "Waiting for the current build to finish...",
        "Building... project",
    ]);
}
