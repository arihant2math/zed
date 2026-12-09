//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/producers/TestRunConfigurationProducerTest.kt

use rover_test_harness::hooks::RunConfigurationProducerKind;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::util::trim_indent;
use serde_json::json;

use super::run;

fn test_test_producer_works_for_annotated_functions(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[test]
                fn test_foo() { as/*caret*/sert!(true); }
            "#,
                ),
            )
            .open();
        });
        f.check_on_top_level("RsFunction");
    });
}

fn test_test_producer_uses_complete_function_path(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
            mod foo_mod {
                #[test]
                fn test_foo() { as/*caret*/sert!(true); }
            }
            "#,
                ),
            )
            .open();
        });
        f.check_on_top_level("RsFunction");
    });
}

fn test_test_producer_disabled_for_non_annotated_functions(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some("fn test_foo() { /*caret*/assert!(true); }"),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_test_producer_remembers_context(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[test]
                fn test_foo() {
                    assert_eq!(2 + 2, 4);
                }

                #[test]
                fn test_bar() {
                    assert_eq!(2 * 2, 4);
                }
            "#,
                ),
            )
            .open();
        });
        let ctx1 = f.find_element_by_text("+");
        let ctx2 = f.find_element_by_text("*");
        f.do_test_remembers_context(RunConfigurationProducerKind::Test, ctx1, ctx2);
    });
}

fn test_test_producer_remembers_context_in_test_mod(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[cfg(test)]
                mod tests {
                    fn foo() {
                        let x = 2 + 2;
                    }

                    #[test]
                    fn test_bar() {
                        let x = 2 * 2;
                    }
                }
            "#,
                ),
            )
            .open();
        });
        let ctx1 = f.find_element_by_text("+");
        let ctx2 = f.find_element_by_text("*");
        f.do_test_remembers_context(RunConfigurationProducerKind::Test, ctx1, ctx2);
    });
}

fn test_test_producer_works_for_modules(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                mod foo {
                    #[test] fn bar() {}

                    #[test] fn baz() {}

                    fn quux() {/*caret*/}
                }
            "#,
                ),
            )
            .open();
        });
        f.check_on_top_level("RsMod");
    });
}

fn test_test_producer_works_for_module_declarations(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.file(
                "src/tests.rs",
                r#"
                #[test]
                fn test() {}
            "#,
            );
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                mod tests/*caret*/;
            "#,
                ),
            )
            .open();
        });
        f.check_on_top_level("RsModDeclItem");
    });
}

fn test_test_producer_works_for_nested_modules_1(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                mod foo {
                    mod bar {
                        #[test] fn bar() {}

                        #[test] fn baz() {}

                        fn quux() { /*caret*/ }
                    }
                }
            "#,
                ),
            )
            .open();
        });
        f.check_on_top_level("RsMod");
    });
}

fn test_test_producer_works_for_nested_modules_2(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                mod foo {
                    mod bar {
                        #[test] fn bar() {}

                        #[test] fn baz() {}
                    }
                    fn quux() { /*caret*/ }
                }
            "#,
                ),
            )
            .open();
        });
        f.check_on_top_level("RsMod");
    });
}

fn test_test_producer_works_for_files(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test("foo", "tests/foo.rs", None).open();
        });
        f.check_on_element(Some("RsFile"));
    });
}

fn test_test_producer_works_for_root_module(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[test] fn bar() {}

                #[test] fn baz() {}

                fn quux() {/*caret*/}
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_meaningful_test_configuration_name(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib("foo", "src/lib.rs", Some("mod bar;"));
            b.file(
                "src/bar/mod.rs",
                r#"
                mod tests {
                    fn quux() /*caret*/{}

                    #[test] fn baz() {}
                }
            "#,
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_take_into_account_path_attribute(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[cfg(test)]
                #[path = "foo.rs"]
                mod test;
            "#,
                ),
            );
            b.file(
                "src/foo.rs",
                r#"
                #[test]
                fn foo() {/*caret*/}
            "#,
            )
            .open();
        });
        f.check_on_top_level("RsFunction");
    });
}

fn test_test_producer_adds_bin_name(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/bin/foo.rs",
                Some(
                    r#"
                #[test]
                fn test_foo() { as/*caret*/sert!(true); }
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_test_configuration_uses_default_environment(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[test]
                fn test_foo() { as/*caret*/sert!(true); }
            "#,
                ),
            )
            .open();
        });
        f.modify_template_configuration(json!({
            "channel": "NIGHTLY",
            "requiredFeatures": false,
            "allFeatures": true,
            "emulateTerminal": true,
            "withSudo": true,
            "buildTarget": "LOCAL",
            "isRedirectInput": true,
            "backtrace": "FULL",
            "env": { "envs": { "FOO": "BAR" }, "passParentEnvs": true },
        }));
        f.check_on_top_level("RsFunction");
    });
}

fn test_test_producer_works_for_multiple_files(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test(
                "foo",
                "tests/foo.rs",
                Some(
                    r#"
                #[test] fn test_foo() {}
            "#,
                ),
            );
            b.test(
                "bar",
                "tests/bar.rs",
                Some(
                    r#"
                #[test] fn test_bar() {}
            "#,
                ),
            );
            b.test(
                "baz",
                "tests/baz.rs",
                Some(
                    r#"
                #[test] fn test_baz() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("tests/foo.rs");
        let file1 = f.file();
        f.fixture.open_file_in_editor("tests/baz.rs");
        let file2 = f.file();
        f.check_on_files(&[file1, file2]);
    });
}

fn test_test_producer_ignores_selected_files_that_contain_no_tests(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test(
                "foo",
                "tests/foo.rs",
                Some(
                    r#"
                #[test] fn test_foo() {}
            "#,
                ),
            );
            b.test(
                "bar",
                "tests/bar.rs",
                Some(
                    r#"
                fn test_bar() {}
            "#,
                ),
            );
            b.test(
                "baz",
                "tests/baz.rs",
                Some(
                    r#"
                #[test] fn test_baz() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("tests/foo.rs");
        let file1 = f.file();
        f.fixture.open_file_in_editor("tests/bar.rs");
        let file2 = f.file();
        f.check_on_files(&[file1, file2]);
    });
}

fn test_test_producer_works_for_tests_source_root(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test(
                "foo",
                "tests/foo.rs",
                Some(
                    r#"
                #[test] fn test_foo() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("tests/foo.rs");
        let source_root = f.containing_directory();
        f.check_on_files(&[source_root]);
    });
}

fn test_test_producer_works_for_directories_inside_tests_source_root(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test(
                "foo",
                "tests/dir/foo.rs",
                Some(
                    r#"
                #[test] fn test_foo() {}
            "#,
                ),
            );
            b.test(
                "bar",
                "tests/dir/bar.rs",
                Some(
                    r#"
                fn test_bar() {}
            "#,
                ),
            );
            b.test(
                "baz",
                "tests/dir/baz.rs",
                Some(
                    r#"
                #[test] fn test_baz() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("tests/dir/foo.rs");
        let dir = f.containing_directory();
        f.check_on_files(&[dir]);
    });
}

fn test_test_producer_doesn_t_works_for_directories_without_tests(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test(
                "foo",
                "tests/foo.rs",
                Some(
                    r#"
                fn foo() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("tests/foo.rs");
        let dir = f.containing_directory();
        f.check_on_files(&[dir]);
    });
}

fn test_test_producer_works_for_project_root(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test(
                "foo",
                "tests/foo.rs",
                Some(
                    r#"
                #[test] fn test_foo() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("tests/foo.rs");
        let package_root = f.fixture.project_dir().clone();
        f.check_on_files(&[package_root]);
    });
}

fn test_ignored_test_is_run_with_ignored_option(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some("#[ignore] #[test] fn test_foo() { /*caret*/assert!(true); }"),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_use_raw_identifier_for_module_named_with_keyword(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib("foo", "src/lib.rs", Some(r#"mod r#struct;"#));
            b.file(
                "src/struct.rs",
                "#[test] fn test_foo() { /*caret*/assert!(true); }",
            )
            .open();
        });
        f.check_on_top_level("RsFunction");
    });
}

fn test_doctest(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(&trim_indent(
                    r#"
                /// Documentation
                /// ```/*caret*/
                /// let a = 5;
                /// ```
                fn foo() {}
            "#,
                )),
            )
            .open();
        });
        f.check_on_top_level("RsDocCodeFence");
    });
}

fn test_ignored_doctest(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(&trim_indent(
                    r#"
                /// Documentation
                /// ```ignore/*caret*/
                /// let a = 5;
                /// ```
                fn foo() {}
            "#,
                )),
            )
            .open();
        });
        f.check_on_top_level("RsDocCodeFence");
    });
}

fn test_module_top_level_doctest(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(&trim_indent(
                    r#"
                mod bar {
                    //! Documentation
                    //! ```/*caret*/
                    //! let a = 5;
                    //! ```
                }
            "#,
                )),
            )
            .open();
        });
        f.check_on_top_level("RsDocCodeFence");
    });
}

fn test_library_top_level_doctest(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(&trim_indent(
                    r#"
                //! Documentation
                //! ```/*caret*/
                //! let a = 5;
                //! ```
            "#,
                )),
            )
            .open();
        });
        f.check_on_top_level("RsDocCodeFence");
    });
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for annotated functions",
        test_test_producer_works_for_annotated_functions,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer uses complete function path",
        test_test_producer_uses_complete_function_path,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer disabled for non annotated functions",
        test_test_producer_disabled_for_non_annotated_functions,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer remembers context",
        test_test_producer_remembers_context,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer remembers context in test mod",
        test_test_producer_remembers_context_in_test_mod,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for modules",
        test_test_producer_works_for_modules,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for module declarations",
        test_test_producer_works_for_module_declarations,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for nested modules 1",
        test_test_producer_works_for_nested_modules_1,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for nested modules 2",
        test_test_producer_works_for_nested_modules_2,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for files",
        test_test_producer_works_for_files,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for root module",
        test_test_producer_works_for_root_module,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test meaningful test configuration name",
        test_meaningful_test_configuration_name,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test take into account path attribute",
        test_take_into_account_path_attribute,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer adds bin name",
        test_test_producer_adds_bin_name,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test configuration uses default environment",
        test_test_configuration_uses_default_environment,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for multiple files",
        test_test_producer_works_for_multiple_files,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer ignores selected files that contain no tests",
        test_test_producer_ignores_selected_files_that_contain_no_tests,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for tests source root",
        test_test_producer_works_for_tests_source_root,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for directories inside tests source root",
        test_test_producer_works_for_directories_inside_tests_source_root,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer doesn't works for directories without tests",
        test_test_producer_doesn_t_works_for_directories_without_tests,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test test producer works for project root",
        test_test_producer_works_for_project_root,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test ignored test is run with ignored option",
        test_ignored_test_is_run_with_ignored_option,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test use raw identifier for module named with keyword",
        test_use_raw_identifier_for_module_named_with_keyword,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test doctest",
        test_doctest,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test ignored doctest",
        test_ignored_doctest,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test module top-level doctest",
        test_module_top_level_doctest,
    );
    runner.register_ported(
        "TestRunConfigurationProducerTest",
        "test library top-level doctest",
        test_library_top_level_doctest,
    );
}
