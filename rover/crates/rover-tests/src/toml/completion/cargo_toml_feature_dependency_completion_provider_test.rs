//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/CargoTomlFeatureDependencyCompletionProviderTest.kt

use rover_test_harness::file_tree::file_tree;
use rover_test_harness::harness::CargoTomlTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_feature_in_another_package(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [features]
                foo = [ "dep<caret>" ]

                [dependencies]
                dep-lib = "0.1.0"
            "#,
        );
        b.dir("dep-lib", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                    [features]
                    feature_foo = []
                "#,
            );
        });
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [features]
            foo = [ "dep-lib/feature_foo<caret>" ]

            [dependencies]
            dep-lib = "0.1.0"
        "#,
        );
}

fn test_feature_in_another_package_without_literal(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [features]
                foo = [ dep<caret> ]

                [dependencies]
                dep-lib = "0.1.0"
            "#,
        );
        b.dir("dep-lib", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                    [features]
                    feature_foo = []
                "#,
            );
        });
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [features]
            foo = [ "dep-lib/feature_foo<caret>" ]

            [dependencies]
            dep-lib = "0.1.0"
        "#,
        );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "CargoTomlFeatureDependencyCompletionProviderTest",
        [
            test_feature_in_another_package,
            test_feature_in_another_package_without_literal
        ]
    );
}
