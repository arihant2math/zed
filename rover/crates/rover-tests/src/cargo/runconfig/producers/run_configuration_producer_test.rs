//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/producers/RunConfigurationProducerTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

use super::run;

fn test_main_fn_is_more_specific_than_test_fn(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/main.rs",
                Some(
                    r#"
                #[test]
                fn main() { /*caret*/ }
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_main_fn_is_more_specific_than_bench_fn(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/main.rs",
                Some(
                    r#"
                #[bench]
                fn main() { /*caret*/ }
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_main_fn_is_more_specific_than_test_mod(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/main.rs",
                Some(
                    r#"
                fn main() { /*caret*/ }
                fn foo() {}
                #[test]
                fn test_foo() {}
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_main_fn_is_more_specific_than_bench_mod(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/main.rs",
                Some(
                    r#"
                fn main() { /*caret*/ }
                fn foo() {}
                #[bench]
                fn bench_foo() {}
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_test_fn_is_more_specific_than_main_mod(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/main.rs",
                Some(
                    r#"
                fn main() {}
                fn foo() {}
                #[test]
                fn test_foo() { /*caret*/ }
                #[bench]
                fn bench_foo() {}
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_bench_fn_is_more_specific_than_main_or_test_mod(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/main.rs",
                Some(
                    r#"
                fn main() {}
                fn foo() {}
                #[test]
                fn test_foo() {}
                #[bench]
                fn bench_foo() { /*caret*/ }
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_test_mod_is_more_specific_than_bench_mod(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/foo.rs",
                Some(
                    r#"
                fn foo() { /*caret*/ }
                #[test]
                fn test_foo() {}
                #[bench]
                fn bench_foo() {}
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_main_mod_is_more_specific_than_test_mod(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin(
                "foo",
                "src/main.rs",
                Some(
                    r#"
                fn main() {}
                fn foo() { /*caret*/ }
                #[test]
                fn test_foo() {}
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_test_mod_decl_is_more_specific_than_main_mod(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.file(
                "src/tests.rs",
                r#"
                #[test]
                fn test() {}
            "#,
            );
            b.bin(
                "foo",
                "src/main.rs",
                Some(
                    r#"
                mod tests/*caret*/;
                fn main() {}
            "#,
                ),
            )
            .open();
        });
        f.check_on_leaf();
    });
}

fn test_hyphen_in_name_works(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.example("hello-world", "example/hello.rs", None).open();
        });
        f.check_on_leaf();
    });
}

fn test_test_producer_doesn_t_works_for_directories_inside_non_tests_source_root(
    ctx: &MethodContext<'_>,
) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test(
                "foo",
                "src/foo.rs",
                Some(
                    r#"
                #[test] fn test_foo() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("src/foo.rs");
        let dir = f.containing_directory();
        f.check_on_files(&[dir]);
    });
}

fn test_bench_producer_doesn_t_works_for_directories_inside_non_benches_source_root(
    ctx: &MethodContext<'_>,
) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.test(
                "foo",
                "src/foo.rs",
                Some(
                    r#"
                #[bench] fn bench_foo() {}
            "#,
                ),
            );
        });
        f.fixture.open_file_in_editor("src/foo.rs");
        let dir = f.containing_directory();
        f.check_on_files(&[dir]);
    });
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test main fn is more specific than test fn",
        test_main_fn_is_more_specific_than_test_fn,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test main fn is more specific than bench fn",
        test_main_fn_is_more_specific_than_bench_fn,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test main fn is more specific than test mod",
        test_main_fn_is_more_specific_than_test_mod,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test main fn is more specific than bench mod",
        test_main_fn_is_more_specific_than_bench_mod,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test test fn is more specific than main mod",
        test_test_fn_is_more_specific_than_main_mod,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test bench fn is more specific than main or test mod",
        test_bench_fn_is_more_specific_than_main_or_test_mod,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test test mod is more specific than bench mod",
        test_test_mod_is_more_specific_than_bench_mod,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test main mod is more specific than test mod",
        test_main_mod_is_more_specific_than_test_mod,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test test mod decl is more specific than main mod",
        test_test_mod_decl_is_more_specific_than_main_mod,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test hyphen in name works",
        test_hyphen_in_name_works,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test test producer doesn't works for directories inside non-tests source root",
        test_test_producer_doesn_t_works_for_directories_inside_non_tests_source_root,
    );
    runner.register_ported(
        "RunConfigurationProducerTest",
        "test bench producer doesn't works for directories inside non-benches source root",
        test_bench_producer_doesn_t_works_for_directories_inside_non_benches_source_root,
    );
}
