//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/lineMarkers/CargoTestRunLineMarkerContributorTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/lineMarkers/CargoBenchRunLineMarkerContributorTest.kt

use rover_test_harness::harness::RsLineMarkerProviderTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

fn base(ctx: &MethodContext<'_>) -> RsLineMarkerProviderTestBase {
    RsLineMarkerProviderTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
}

fn test_mod_decl(ctx: &MethodContext<'_>) {
    base(ctx).do_test_by_file_tree("lib.rs", |b| {
        b.rust(
            "tests.rs",
            r#"
            #[test]
            fn test() {}
        "#,
        );
        b.rust("no_tests.rs", "");
        b.rust(
            "lib.rs",
            r#"
            mod tests; // - Test lib::tests
            mod no_tests;
        "#,
        );
    });
}

fn test_tests_in_dependency(ctx: &MethodContext<'_>) {
    base(ctx).do_test_by_file_tree("dep-lib/lib.rs", |b| {
        b.dir("dep-lib", |b| {
            b.rust(
                "lib.rs",
                r#"
                /// ```
                /// let a = 5;
                /// ```
                fn foo() {}
                #[test]
                fn test() {}
            "#,
            );
        });
    });
}

fn test_bench_mod_decl(ctx: &MethodContext<'_>) {
    base(ctx).do_test_by_file_tree("lib.rs", |b| {
        b.rust(
            "tests.rs",
            r#"
            #[bench]
            fn bench() {}
        "#,
        );
        b.rust("no_tests.rs", "");
        b.rust(
            "lib.rs",
            r#"
            mod tests; // - Bench lib::tests
            mod no_tests;
        "#,
        );
    });
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "CargoTestRunLineMarkerContributorTest",
        "test mod decl",
        test_mod_decl,
    );
    runner.register_ported(
        "CargoTestRunLineMarkerContributorTest",
        "test tests in dependency",
        test_tests_in_dependency,
    );
    runner.register_ported(
        "CargoBenchRunLineMarkerContributorTest",
        "test mod decl",
        test_bench_mod_decl,
    );
}
