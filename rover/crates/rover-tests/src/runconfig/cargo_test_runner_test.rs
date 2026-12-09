//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/test/CargoTestRunnerTest.kt

use rover_base::ids::FileId;
use rover_cargo::toolchain::RustChannel;
use rover_test_harness::file_tree::{FileTreeBuilder, TestProject};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::runconfig::TestProxy;
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::trim_indent;

use super::register_toolchain_tests;

const CLASS: &str = "CargoTestRunnerTest";

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        CLASS,
        &[
            ("test test statuses", test_test_statuses),
            ("test bench statuses", test_bench_statuses),
            ("test long output", test_long_output),
            ("test doctests statuses", test_doctests_statuses),
            (
                "test not executed tests are not shown",
                test_not_executed_tests_are_not_shown,
            ),
            (
                "test regular tests and doc tests",
                test_regular_tests_and_doc_tests,
            ),
            ("test doctests only", test_doctests_only),
            ("test multiple failed tests", test_multiple_failed_tests),
            ("test tests in submodules", test_tests_in_submodules),
            ("test tests in mod decl", test_tests_in_mod_decl),
            (
                "test test in custom bin target",
                test_test_in_custom_bin_target,
            ),
            (
                "test test in custom test target",
                test_test_in_custom_test_target,
            ),
            ("test tests in project", test_tests_in_project),
            ("test tests in package", test_tests_in_package),
            (
                "test tests in tests source root",
                test_tests_in_tests_source_root,
            ),
            (
                "test tests in directory under tests source root",
                test_tests_in_directory_under_tests_source_root,
            ),
            ("test test location", test_test_location),
            ("test test mod location", test_test_mod_location),
            ("test nested test location", test_nested_test_location),
            ("test doctest location 1", test_doctest_location_1),
            ("test doctest location 2", test_doctest_location_2),
            ("test test duration", test_test_duration),
        ],
    );
}

fn sandbox_manifest(it: &mut FileTreeBuilder) {
    it.toml(
        "Cargo.toml",
        r#"
            [package]
            name = "sandbox"
            version = "0.1.0"
            authors = []
        "#,
    );
}

fn sandbox_lib(fixture: &ToolchainFixture, lib: &str) -> TestProject {
    fixture.build_project(|it| {
        sandbox_manifest(it);
        it.dir("src", |it| {
            it.rust("lib.rs", lib);
        });
    })
}

fn test_test_statuses(fixture: &mut ToolchainFixture) {
    sandbox_lib(
        fixture,
        r#"
            #[test]
            fn test_should_pass() {}

            #[test]
            fn test_should_fail() {
                assert_eq!(1, 2)
            }

            #[test]
            #[ignore]
            fn test_ignored() {}
        "#,
    );
    let source_element = fixture.cargo_project_directory_id();

    check_test_tree(
        fixture,
        r#"
            [root](-)
            .sandbox(-)
            ..test_ignored(~)
            ..test_should_fail(-)
            ..test_should_pass(+)
        "#,
        Some(source_element),
        false,
    );
}

fn test_bench_statuses(fixture: &mut ToolchainFixture) {
    if fixture.channel() != RustChannel::Nightly {
        return;
    }

    let test_project = sandbox_lib(
        fixture,
        r#"
            #![feature(test)]
            /*caret*/

            extern crate test;

            use test::Bencher;

            #[bench]
            fn bench_should_pass(b: &mut Bencher) {}

            #[bench]
            fn bench_should_fail(b: &mut Bencher) {
                assert_eq!(1, 2)
            }

            #[bench]
            #[ignore]
            fn bench_ignored(b: &mut Bencher) {}
        "#,
    );
    let source_element = fixture.configure_from_temp_project_file(test_project.file_with_caret());

    check_bench_tree(
        fixture,
        r#"
            [root](-)
            .sandbox(-)
            ..bench_ignored(~)
            ..bench_should_fail(-)
            ..bench_should_pass(+)
        "#,
        Some(source_element),
    );
}

fn test_long_output(fixture: &mut ToolchainFixture) {
    fixture.build_project(|it| {
        sandbox_manifest(it);
        it.dir("src", |it| {
            it.file("long_output.txt", Some(&"0".repeat(9000)));
            it.rust(
                "lib.rs",
                r#"
                    #[test]
                    fn test_long_output() {
                        println!("{}", include_str!("long_output.txt"));
                    }
                "#,
            );
        });
    });
    let source_element = fixture.cargo_project_directory_id();

    check_test_tree(
        fixture,
        r#"
            [root](+)
            .sandbox(+)
            ..test_long_output(+)
        "#,
        Some(source_element),
        false,
    );
}

fn test_doctests_statuses(fixture: &mut ToolchainFixture) {
    sandbox_lib(
        fixture,
        r#"
            /// ```
            /// true;
            /// ```
            pub fn doctest_should_pass() {}
            /// ```
            /// assert_eq!(1, 2);
            /// ```
            pub fn doctest_should_fail() {}
            /// ```
            /// true;
            /// ```
            /// ```
            /// assert_eq!(1, 2);
            /// ```
            pub fn many_doctests() {}
            /// ```
            /// true;
            /// ```
            pub mod non_fn_doctest_should_pass {}
            /// ```
            /// assert_eq!(1, 2);
            /// ```
            pub mod non_fn_doctest_should_fail {}
            /// ```
            /// true;
            /// ```
            pub mod mod_with_doctests_should_pass {
                /// ```
                /// true;
                /// ```
                pub fn doctest_should_pass() {}
                /// ```
                /// assert_eq!(1, 2);
                /// ```
                pub fn doctest_should_fail() {}
            }
            /// ```
            /// assert_eq!(1, 2);
            /// ```
            pub mod mod_with_doctests_should_fail {
                /// ```
                /// true;
                /// ```
                pub fn doctest_should_pass() {}
                /// ```
                /// assert_eq!(1, 2);
                /// ```
                pub fn doctest_should_fail() {}
            }
        "#,
    );
    let source_element = fixture.cargo_project_directory_id();

    check_test_tree(
        fixture,
        r#"
            [root](-)
            .sandbox (doc-tests)(-)
            ..doctest_should_fail (line 5)(-)
            ..doctest_should_pass (line 1)(+)
            ..many_doctests (line 12)(-)
            ..many_doctests (line 9)(+)
            ..mod_with_doctests_should_fail (line 37)(-)
            ..mod_with_doctests_should_fail(-)
            ...doctest_should_fail (line 45)(-)
            ...doctest_should_pass (line 41)(+)
            ..mod_with_doctests_should_pass (line 24)(+)
            ..mod_with_doctests_should_pass(-)
            ...doctest_should_fail (line 32)(-)
            ...doctest_should_pass (line 28)(+)
            ..non_fn_doctest_should_fail (line 20)(-)
            ..non_fn_doctest_should_pass (line 16)(+)
        "#,
        Some(source_element),
        false,
    );
}

fn test_not_executed_tests_are_not_shown(fixture: &mut ToolchainFixture) {
    let test_project = sandbox_lib(
        fixture,
        r#"
            #[test]
            fn test_should_pass() {}

            #[test]
            fn test_should_fail() {
                /*caret*/
                assert_eq!(1, 2)
            }

            #[test]
            #[ignore]
            fn test_ignored() {}

            /// ```
            /// true;
            /// ```
            pub fn doctest_should_pass() {}
        "#,
    );
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    check_test_tree(
        fixture,
        r#"
            [root](-)
            .sandbox(-)
            ..test_should_fail(-)
        "#,
        None,
        false,
    );
}

const REGULAR_AND_DOC_TESTS: &str = r#"
    #[test]
    fn test_should_pass() {}

    #[test]
    fn test_should_fail() {
        assert_eq!(1, 2)
    }

    /// ```
    /// true;
    /// ```
    pub fn doctest_should_pass() {}

    /// ```
    /// assert_eq!(1, 2);
    /// ```
    pub fn doctest_should_fail() {}
"#;

fn test_regular_tests_and_doc_tests(fixture: &mut ToolchainFixture) {
    sandbox_lib(fixture, REGULAR_AND_DOC_TESTS);
    let source_element = fixture.cargo_project_directory_id();

    check_test_tree(
        fixture,
        r#"
            [root](-)
            .sandbox(-)
            ..test_should_fail(-)
            ..test_should_pass(+)
            .sandbox (doc-tests)(-)
            ..doctest_should_fail (line 14)(-)
            ..doctest_should_pass (line 9)(+)
        "#,
        Some(source_element),
        false,
    );
}

fn test_doctests_only(fixture: &mut ToolchainFixture) {
    sandbox_lib(fixture, REGULAR_AND_DOC_TESTS);
    let source_element = fixture.cargo_project_directory_id();

    check_test_tree(
        fixture,
        r#"
            [root](-)
            .sandbox (doc-tests)(-)
            ..doctest_should_fail (line 14)(-)
            ..doctest_should_pass (line 9)(+)
        "#,
        Some(source_element),
        true,
    );
}

fn test_multiple_failed_tests(fixture: &mut ToolchainFixture) {
    sandbox_lib(
        fixture,
        r#"
            #[test]
            fn test_should_fail_1() {
                assert_eq!(1, 2)
            }

            #[test]
            fn test_should_fail_2() {
                assert_eq!(2, 3)
            }
        "#,
    );
    let source_element = fixture.cargo_project_directory_id();

    check_test_tree(
        fixture,
        r#"
            [root](-)
            .sandbox(-)
            ..test_should_fail_1(-)
            ..test_should_fail_2(-)
        "#,
        Some(source_element),
        false,
    );
}

fn test_tests_in_submodules(fixture: &mut ToolchainFixture) {
    let test_project = sandbox_lib(
        fixture,
        r#"
            #[cfg(test)]
            mod /*caret*/suite_should_fail {
                #[test]
                fn test_should_pass() {}

                mod nested_suite_should_fail {
                    #[test]
                    fn test_should_pass() {}

                    #[test]
                    fn test_should_fail() { panic!(":(") }
                }

                mod nested_suite_should_pass {
                    #[test]
                    fn test_should_pass() {}
                }
            }
        "#,
    );
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    check_test_tree(
        fixture,
        r#"
            [root](-)
            .sandbox(-)
            ..suite_should_fail(-)
            ...nested_suite_should_fail(-)
            ....test_should_fail(-)
            ....test_should_pass(+)
            ...nested_suite_should_pass(+)
            ....test_should_pass(+)
            ...test_should_pass(+)
        "#,
        None,
        false,
    );
}

fn test_tests_in_mod_decl(fixture: &mut ToolchainFixture) {
    let test_project = fixture.build_project(|it| {
        sandbox_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "lib.rs",
                r#"
                    mod tests/*caret*/;
                    #[test]
                    fn test_should_pass() {}
                "#,
            );
            it.rust(
                "tests.rs",
                r#"
                    #[test]
                    fn test_should_pass() {}
                "#,
            );
        });
    });
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    check_test_tree(
        fixture,
        r#"
            [root](+)
            .sandbox(+)
            ..tests(+)
            ...test_should_pass(+)
        "#,
        None,
        false,
    );
}

fn test_test_in_custom_bin_target(fixture: &mut ToolchainFixture) {
    let test_project = fixture.build_project(|it| {
        it.toml(
            "Cargo.toml",
            r#"
                [package]
                name = "sandbox"
                version = "0.1.0"
                authors = []

                [[bin]]
                name = "main"
                path = "src/main.rs"
            "#,
        );
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    fn main() {}

                    #[test]
                    fn test_should_pass() { /*caret*/ }
                "#,
            );
        });
    });
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    check_test_tree(
        fixture,
        r#"
            [root](+)
            .main(+)
            ..test_should_pass(+)
        "#,
        None,
        false,
    );
}

fn test_test_in_custom_test_target(fixture: &mut ToolchainFixture) {
    let test_project = fixture.build_project(|it| {
        it.toml(
            "Cargo.toml",
            r#"
                [package]
                name = "sandbox"
                version = "0.1.0"
                authors = []

                [[test]]
                name = "tests"
                path = "tests/tests.rs"
            "#,
        );
        it.dir("tests", |it| {
            it.rust(
                "tests.rs",
                r#"
                    #[test]
                    fn test_should_pass() { /*caret*/ }
                "#,
            );
        });
    });
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    check_test_tree(
        fixture,
        r#"
            [root](+)
            .tests(+)
            ..test_should_pass(+)
        "#,
        None,
        false,
    );
}

fn workspace_manifest(it: &mut FileTreeBuilder) {
    it.toml(
        "Cargo.toml",
        r#"
            [workspace]
            members = [
                "package1",
                "package2",
            ]
        "#,
    );
}

/// A package with tests in its library, binary and integration test targets.
fn package_with_all_targets(it: &mut FileTreeBuilder, name: &str) {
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
            it.rust(
                "lib.rs",
                r#"
                    #[test]
                    fn test() {}
                "#,
            );
            it.rust(
                "main.rs",
                r#"
                    fn main() {}

                    #[test]
                    fn test() {}
                "#,
            );
        });
        it.dir("tests", |it| {
            it.rust(
                &format!("{name}.rs"),
                r#"
                    #[test]
                    fn test() {}
                "#,
            );
        });
    });
}

fn test_tests_in_project(fixture: &mut ToolchainFixture) {
    fixture.build_project(|it| {
        workspace_manifest(it);
        package_with_all_targets(it, "package1");
        package_with_all_targets(it, "package2");
    });
    let source_element = fixture.cargo_project_directory_id();

    check_test_tree(
        fixture,
        r#"
            [root](+)
            .package1(+)
            ..test(+)
            .package1(+)
            ..test(+)
            .package1(+)
            ..test(+)
            .package2(+)
            ..test(+)
            .package2(+)
            ..test(+)
            .package2(+)
            ..test(+)
        "#,
        Some(source_element),
        false,
    );
}

fn test_tests_in_package(fixture: &mut ToolchainFixture) {
    fixture.build_project(|it| {
        workspace_manifest(it);
        package_with_all_targets(it, "package1");
        it.dir("package2", |it| {
            it.toml(
                "Cargo.toml",
                r#"
                    [package]
                    name = "package2"
                    version = "0.1.0"
                    authors = []
                "#,
            );
            it.dir("src", |it| {
                it.rust(
                    "lib.rs",
                    r#"
                        #[test]
                        fn test() {}
                    "#,
                );
            });
        });
    });
    let source_element = fixture
        .find_file_by_relative_path("package1")
        .expect("package1 exists");

    check_test_tree(
        fixture,
        r#"
            [root](+)
            .package1(+)
            ..test(+)
            .package1(+)
            ..test(+)
            .package1(+)
            ..test(+)
        "#,
        Some(source_element),
        false,
    );
}

fn test_tests_in_tests_source_root(fixture: &mut ToolchainFixture) {
    fixture.build_project(|it| {
        it.toml(
            "Cargo.toml",
            r#"
                [package]
                name = "package"
                version = "0.1.0"
                authors = []
            "#,
        );
        it.dir("src", |it| {
            it.rust(
                "lib.rs",
                r#"
                    #[test]
                    fn test() {}
                "#,
            );
        });
        it.dir("tests", |it| {
            it.rust(
                "tests1.rs",
                r#"
                    #[test]
                    fn test() {}
                "#,
            );
            it.rust(
                "tests2.rs",
                r#"
                    #[test]
                    fn test() {}
                "#,
            );
        });
    });
    let source_element = fixture
        .find_file_by_relative_path("tests")
        .expect("tests exists");

    check_test_tree(
        fixture,
        r#"
            [root](+)
            .tests1(+)
            ..test(+)
            .tests2(+)
            ..test(+)
        "#,
        Some(source_element),
        false,
    );
}

fn test_tests_in_directory_under_tests_source_root(fixture: &mut ToolchainFixture) {
    fixture.build_project(|it| {
        it.toml(
            "Cargo.toml",
            r#"
                [package]
                name = "package"
                version = "0.1.0"
                authors = []

                [[test]]
                name = "tests1"
                path = "tests/tests1.rs"

                [[test]]
                name = "tests2"
                path = "tests/subdir/tests2.rs"
            "#,
        );
        it.dir("tests", |it| {
            it.rust(
                "tests1.rs",
                r#"
                    #[test]
                    fn test() {}
                "#,
            );
            it.dir("subdir", |it| {
                it.rust(
                    "tests2.rs",
                    r#"
                        #[test]
                        fn test() {}
                    "#,
                );
            });
        });
    });
    let source_element = fixture
        .find_file_by_relative_path("tests/subdir")
        .expect("tests/subdir exists");

    check_test_tree(
        fixture,
        r#"
            [root](+)
            .tests2(+)
            ..test(+)
        "#,
        Some(source_element),
        false,
    );
}

fn test_test_location(fixture: &mut ToolchainFixture) {
    let test_project = sandbox_lib(
        fixture,
        r#"
            #[test]
            fn /*caret*/test() {}
        "#,
    );
    check_test_location(fixture, "sandbox::test", &test_project);
}

fn test_test_mod_location(fixture: &mut ToolchainFixture) {
    let test_project = sandbox_lib(
        fixture,
        r#"
            #[cfg(test)]
            mod /*caret*/test_mod {
                #[test]
                fn test() {}
            }
        "#,
    );
    check_test_location(fixture, "sandbox::test_mod", &test_project);
}

fn test_nested_test_location(fixture: &mut ToolchainFixture) {
    let test_project = sandbox_lib(
        fixture,
        r#"
            #[cfg(test)]
            mod test_mod {
                #[test]
                fn /*caret*/test() {}
            }

            #[test]
            fn test() {}
        "#,
    );
    check_test_location(fixture, "sandbox::test_mod::test", &test_project);
}

fn test_doctest_location_1(fixture: &mut ToolchainFixture) {
    let test_project = sandbox_lib(
        fixture,
        r#"
            /*caret*//// ```
            /// 1;
            /// ```
            /// ```
            /// 2;
            /// ```
            pub fn doctest() {}
        "#,
    );
    check_test_location(
        fixture,
        "sandbox (doc-tests)::doctest (line 1)",
        &test_project,
    );
}

fn test_doctest_location_2(fixture: &mut ToolchainFixture) {
    let test_project = sandbox_lib(
        fixture,
        r#"
            /// ```
            /// 1;
            /// ```
            /*caret*//// ```
            /// 2;
            /// ```
            pub fn doctest() {}
        "#,
    );
    check_test_location(
        fixture,
        "sandbox (doc-tests)::doctest (line 4)",
        &test_project,
    );
}

fn test_test_duration(fixture: &mut ToolchainFixture) {
    sandbox_lib(
        fixture,
        r#"
            use std::thread;

            #[test]
            fn test1() {
                thread::sleep_ms(2000);
            }

            #[test]
            fn test2() {}
        "#,
    );
    let source_element = fixture.cargo_project_directory_id();
    let configuration = fixture.create_test_run_configuration_from_context(Some(source_element));
    let tree = fixture.execute_and_get_test_root(&configuration);
    let root = tree.root();

    let test1 = root.find_test_by_name("sandbox::test1");
    let test1_duration = test1.duration().expect("test1 has a duration");
    assert!(test1_duration > 1000, "The `test1` duration too short");

    let test2 = root.find_test_by_name("sandbox::test2");
    let test2_duration = test2.duration().expect("test2 has a duration");
    assert!(test2_duration < 100, "The `test2` duration too long");

    let module = root.find_test_by_name("sandbox");
    assert!(
        module.duration() == Some(test1_duration + test2_duration),
        "The `sandbox` mod duration is not the sum of durations of containing tests"
    );
}

#[track_caller]
fn check_test_tree(
    fixture: &mut ToolchainFixture,
    expected_formatted_test_tree: &str,
    source_element: Option<FileId>,
    only_doctests: bool,
) {
    let mut configuration = fixture.create_test_run_configuration_from_context(source_element);
    if only_doctests {
        let clean = configuration.clean(fixture.db());
        let mut cmd = clean.ok().expect("a valid configuration").cmd.clone();
        cmd.additional_arguments.insert(0, "--doc".to_owned());
        configuration.set_from_cmd(&cmd);
    }
    let tree = fixture.execute_and_get_test_root(&configuration);
    assert_eq!(
        trim_indent(expected_formatted_test_tree),
        formatted_test_tree(tree.root())
    );
}

#[track_caller]
fn check_bench_tree(
    fixture: &mut ToolchainFixture,
    expected_formatted_bench_tree: &str,
    source_element: Option<FileId>,
) {
    let configuration = fixture.create_bench_run_configuration_from_context(source_element);
    let tree = fixture.execute_and_get_test_root(&configuration);
    assert_eq!(
        trim_indent(expected_formatted_bench_tree),
        formatted_test_tree(tree.root())
    );
}

#[track_caller]
fn check_test_location(
    fixture: &mut ToolchainFixture,
    test_name: &str,
    test_project: &TestProject,
) {
    let file_with_caret = test_project.file_with_caret();
    let file = test_project.file(fixture.vfs(), file_with_caret);
    let expected_text = fixture
        .db()
        .file_text(file)
        .expect("the file with the caret has a text")
        .to_string();
    fixture.configure_from_temp_project_file(file_with_caret);
    fixture.editor_mut().move_caret_to_offset(0.into());
    let source_element = fixture.cargo_project_directory_id();
    let configuration = fixture.create_test_run_configuration_from_context(Some(source_element));
    let tree = fixture.execute_and_get_test_root(&configuration);
    let test = tree.root().find_test_by_name(test_name);
    let (_, offset) = fixture
        .test_location(test)
        .expect("the test has a location");
    fixture.editor_mut().move_caret_to_offset(offset);
    fixture.check_result(&expected_text);
}

fn formatted_test_tree(root: TestProxy<'_>) -> String {
    if root.was_terminated() {
        return "Test terminated".to_owned();
    }
    let mut out = String::new();
    format_level(&mut out, root, 0);
    out
}

fn format_level(out: &mut String, test: TestProxy<'_>, level: usize) {
    out.push_str(&".".repeat(level));
    out.push_str(test.name());
    out.push_str(if test.was_terminated() {
        "[T]"
    } else if test.is_passed() {
        "(+)"
    } else if test.is_ignored() {
        "(~)"
    } else {
        "(-)"
    });
    for child in test.children() {
        out.push('\n');
        format_level(out, child, level + 1);
    }
}
