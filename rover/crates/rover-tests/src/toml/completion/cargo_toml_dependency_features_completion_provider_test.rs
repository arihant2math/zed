//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/CargoTomlDependencyFeaturesCompletionProviderTest.kt

use rover_test_harness::file_tree::file_tree;
use rover_test_harness::harness::CargoTomlTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_inline_dependency_feature(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [dependencies]
                dep-lib = { version = "0.1.0", features = ["f<caret>"] }
            "#,
        );
        b.dir("dep-lib", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                    [features]
                    foo = []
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
            [dependencies]
            dep-lib = { version = "0.1.0", features = ["foo<caret>"] }
        "#,
        );
}

fn test_inline_dependency_feature_without_literal(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [dependencies]
                dep-lib = { version = "0.1.0", features = [f<caret>] }
            "#,
        );
        b.dir("dep-lib", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                    [features]
                    foo = []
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
            [dependencies]
            dep-lib = { version = "0.1.0", features = ["foo<caret>"] }
        "#,
        );
}

fn test_table_dependency_feature(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [dependencies.dep-lib]
                version = "0.1.0"
                features = ["f<caret>"]
            "#,
        );
        b.dir("dep-lib", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                    [features]
                    foo = []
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
            [dependencies.dep-lib]
            version = "0.1.0"
            features = ["foo<caret>"]
        "#,
        );
}

fn test_table_dependency_feature_without_literal(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [dependencies.dep-lib]
                version = "0.1.0"
                features = [f<caret>]
            "#,
        );
        b.dir("dep-lib", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                    [features]
                    foo = []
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
            [dependencies.dep-lib]
            version = "0.1.0"
            features = ["foo<caret>"]
        "#,
        );
}

fn test_for_duplicates_in_inline_dependency_feature(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [dependencies]
                dep-lib = { version = "0.1.0", features = ["foo", "<caret>"] }
            "#,
        );
        b.dir("dep-lib", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                    [features]
                    foo = []
                    bar = []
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
            [dependencies]
            dep-lib = { version = "0.1.0", features = ["foo", "bar<caret>"] }
        "#,
        );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "CargoTomlDependencyFeaturesCompletionProviderTest",
        [
            test_inline_dependency_feature,
            test_inline_dependency_feature_without_literal,
            test_table_dependency_feature,
            test_table_dependency_feature_without_literal,
            test_for_duplicates_in_inline_dependency_feature
        ]
    );
}
