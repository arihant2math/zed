//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/RsCfgFeatureCompletionProviderTest.kt

use rover_test_harness::file_tree::file_tree;
use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_simple_in_literal(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [features]
            foo = []
        "#,
        );
        b.rust(
            "main.rs",
            r#"
            #[cfg(feature = "/*caret*/")]
            fn foo() {}
        "#,
        );
    });
    RsCompletionTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
        #[cfg(feature = "foo")]
        fn foo() {}
    "#,
            false,
        );
}

fn test_simple_without_literal(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [features]
            foo = []
        "#,
        );
        b.rust(
            "main.rs",
            r#"
            #[cfg(feature = /*caret*/)]
            fn foo() {}
        "#,
        );
    });
    RsCompletionTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
        #[cfg(feature = "foo")]
        fn foo() {}
    "#,
            false,
        );
}

fn test_complex_in_literal(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [features]
            foo = []
            bar = []
            qux = []
        "#,
        );
        b.rust(
            "main.rs",
            r#"
            #[cfg(any(feature = "foo", feature = "b/*caret*/", feature = "qux"))]
            fn foo() {}
        "#,
        );
    });
    RsCompletionTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
        #[cfg(any(feature = "foo", feature = "bar", feature = "qux"))]
        fn foo() {}
    "#,
            false,
        );
}

fn test_complex_without_literal(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [features]
            foo = []
            bar = []
            qux = []
        "#,
        );
        b.rust(
            "main.rs",
            r#"
            #[cfg(any(feature = "foo", feature = b/*caret*/, feature = "qux"))]
            fn foo() {}
        "#,
        );
    });
    RsCompletionTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
        #[cfg(any(feature = "foo", feature = "bar", feature = "qux"))]
        fn foo() {}
    "#,
            false,
        );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsCfgFeatureCompletionProviderTest",
        [
            test_simple_in_literal,
            test_simple_without_literal,
            test_complex_in_literal,
            test_complex_without_literal
        ]
    );
}
