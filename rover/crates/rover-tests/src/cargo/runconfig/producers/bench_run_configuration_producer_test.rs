//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/producers/BenchRunConfigurationProducerTest.kt

use rover_test_harness::hooks::RunConfigurationProducerKind;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use serde_json::json;

use super::run;

fn test_bench_producer_works_for_annotated_functions(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[bench]
                fn bench_foo() { as/*caret*/sert!(true); }
            "#,
                ),
            )
            .open();
        });
        f.check_on_top_level("RsFunction");
    });
}

fn test_bench_producer_uses_complete_function_path(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
            mod foo_mod {
                #[bench]
                fn bench_foo() { as/*caret*/sert!(true); }
            }
            "#,
                ),
            )
            .open();
        });
        f.check_on_top_level("RsFunction");
    });
}

fn test_bench_producer_disabled_for_non_annotated_functions(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some("fn bench_foo() { /*caret*/assert!(true); }"),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_bench_producer_remembers_context(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[bench]
                fn bench_foo() {
                    assert_eq!(2 + 2, 4);
                }
                 #[bench]
                fn bench_bar() {
                    assert_eq!(2 * 2, 4);
                }
            "#,
                ),
            )
            .open();
        });
        let ctx1 = f.find_element_by_text("+");
        let ctx2 = f.find_element_by_text("*");
        f.do_test_remembers_context(RunConfigurationProducerKind::Bench, ctx1, ctx2);
    });
}

fn test_bench_producer_remembers_context_in_test_mod(ctx: &MethodContext<'_>) {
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

                    #[bench]
                    fn bench_bar() {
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
        f.do_test_remembers_context(RunConfigurationProducerKind::Bench, ctx1, ctx2);
    });
}

fn test_bench_producer_works_for_modules(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                mod foo {
                    #[bench] fn bar() {}

                    #[bench] fn baz() {}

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

fn test_bench_producer_works_for_module_declarations(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.file(
                "src/tests.rs",
                r#"
                #[bench]
                fn bench() {}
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

fn test_bench_producer_works_for_nested_modules_1(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                mod foo {
                    mod bar {
                        #[bench] fn bar() {}

                        #[bench] fn baz() {}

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

fn test_bench_producer_works_for_nested_modules_2(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                mod foo {
                    mod bar {
                        #[bench] fn bar() {}

                        #[bench] fn baz() {}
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

fn test_bench_producer_works_for_files(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bench("foo", "benches/foo.rs", None).open();
        });
        f.check_on_element(Some("RsFile"));
    });
}

fn test_bench_producer_works_for_root_module(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[bench] fn bar() {}

                #[bench] fn baz() {}

                fn quux() {/*caret*/}
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_meaningful_bench_configuration_name(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib("foo", "src/lib.rs", Some("mod bar;"));
            b.file(
                "src/bar/mod.rs",
                r#"
                mod tests {
                    fn quux() /*caret*/{}

                    #[bench] fn baz() {}
                }
            "#,
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_bench_producer_adds_bin_name(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/bin/foo.rs",
                Some(
                    r#"
                #[bench]
                fn bench_foo() { as/*caret*/sert!(true); }
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_bench_configuration_uses_default_environment(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                #[bench]
                fn bench_foo() { as/*caret*/sert!(true); }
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

fn test_bench_producer_works_for_multiple_files(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bench(
                "foo",
                "benches/foo.rs",
                Some(
                    r#"
                #[bench] fn bench_foo() {}
            "#,
                ),
            );
            b.bench(
                "bar",
                "benches/bar.rs",
                Some(
                    r#"
                #[bench] fn bench_bar() {}
            "#,
                ),
            );
            b.bench(
                "baz",
                "benches/baz.rs",
                Some(
                    r#"
                #[bench] fn bench_baz() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("benches/foo.rs");
        let file1 = f.file();
        f.fixture.open_file_in_editor("benches/baz.rs");
        let file2 = f.file();
        f.check_on_files(&[file1, file2]);
    });
}

fn test_bench_producer_ignores_selected_files_that_contain_no_benches(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bench(
                "foo",
                "benches/foo.rs",
                Some(
                    r#"
                #[bench] fn bench_foo() {}
            "#,
                ),
            );
            b.bench(
                "bar",
                "benches/bar.rs",
                Some(
                    r#"
                fn bench_bar() {}
            "#,
                ),
            );
            b.bench(
                "baz",
                "benches/baz.rs",
                Some(
                    r#"
                #[bench] fn bench_baz() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("benches/foo.rs");
        let file1 = f.file();
        f.fixture.open_file_in_editor("benches/bar.rs");
        let file2 = f.file();
        f.check_on_files(&[file1, file2]);
    });
}

fn test_bench_producer_works_for_benches_source_root(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bench(
                "foo",
                "benches/foo.rs",
                Some(
                    r#"
                #[bench] fn bench_foo() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("benches/foo.rs");
        let source_root = f.containing_directory();
        f.check_on_files(&[source_root]);
    });
}

fn test_bench_producer_works_for_directories_inside_benches_source_root(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bench(
                "foo",
                "benches/dir/foo.rs",
                Some(
                    r#"
                #[bench] fn bench_foo() {}
            "#,
                ),
            );
            b.bench(
                "bar",
                "benches/dir/bar.rs",
                Some(
                    r#"
                fn bench_bar() {}
            "#,
                ),
            );
            b.bench(
                "baz",
                "benches/dir/baz.rs",
                Some(
                    r#"
                #[bench] fn bench_baz() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("benches/dir/foo.rs");
        let dir = f.containing_directory();
        f.check_on_files(&[dir]);
    });
}

fn test_bench_producer_doesn_t_works_for_directories_without_benches(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bench(
                "foo",
                "benches/foo.rs",
                Some(
                    r#"
                fn foo() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("benches/foo.rs");
        let dir = f.containing_directory();
        f.check_on_files(&[dir]);
    });
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for annotated functions",
        test_bench_producer_works_for_annotated_functions,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer uses complete function path",
        test_bench_producer_uses_complete_function_path,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer disabled for non annotated functions",
        test_bench_producer_disabled_for_non_annotated_functions,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer remembers context",
        test_bench_producer_remembers_context,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer remembers context in test mod",
        test_bench_producer_remembers_context_in_test_mod,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for modules",
        test_bench_producer_works_for_modules,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for module declarations",
        test_bench_producer_works_for_module_declarations,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for nested modules 1",
        test_bench_producer_works_for_nested_modules_1,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for nested modules 2",
        test_bench_producer_works_for_nested_modules_2,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for files",
        test_bench_producer_works_for_files,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for root module",
        test_bench_producer_works_for_root_module,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test meaningful bench configuration name",
        test_meaningful_bench_configuration_name,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer adds bin name",
        test_bench_producer_adds_bin_name,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench configuration uses default environment",
        test_bench_configuration_uses_default_environment,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for multiple files",
        test_bench_producer_works_for_multiple_files,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer ignores selected files that contain no benches",
        test_bench_producer_ignores_selected_files_that_contain_no_benches,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for benches source root",
        test_bench_producer_works_for_benches_source_root,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer works for directories inside benches source root",
        test_bench_producer_works_for_directories_inside_benches_source_root,
    );
    runner.register_ported(
        "BenchRunConfigurationProducerTest",
        "test bench producer doesn't works for directories without benches",
        test_bench_producer_doesn_t_works_for_directories_without_benches,
    );
}
