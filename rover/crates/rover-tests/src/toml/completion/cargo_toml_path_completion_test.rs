//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/CargoTomlPathCompletionTest.kt

use rover_test_harness::file_tree::file_tree;
use rover_test_harness::harness::CargoTomlTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_workspace_completion_1(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [workspace]
                members = [ "fo<caret>" ]
            "#,
        );
        b.dir("foo", |_| {});
        b.rust("foo.rs", "");
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [workspace]
            members = [ "foo<caret>" ]
        "#,
        );
}

fn test_workspace_completion_2(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [workspace]
                default-members = [ "fo<caret>" ]
            "#,
        );
        b.dir("foo", |_| {});
        b.rust("foo.rs", "");
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [workspace]
            default-members = [ "foo<caret>" ]
        "#,
        );
}

fn test_path_1(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [lib]
                path = "foo/li<caret>"
            "#,
        );
        b.dir("foo", |b| {
            b.rust("lib.rs", "");
            b.file("lib.in", Some(""));
        });
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [lib]
            path = "foo/lib.rs<caret>"
        "#,
        );
}

fn test_path_2(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [[bin]]
                path = "foo/ba<caret>"
            "#,
        );
        b.dir("foo", |b| {
            b.dir("bar", |b| {
                b.rust("lib.rs", "");
            });
            b.file("bar.txt", Some(""));
        });
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [[bin]]
            path = "foo/bar<caret>"
        "#,
        );
}

fn test_path_3(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [dependencies]
                bar = { path = "foo/ba<caret>" }
            "#,
        );
        b.dir("foo", |b| {
            b.dir("bar", |_| {});
            b.rust("bar.rs", "");
        });
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [dependencies]
            bar = { path = "foo/bar<caret>" }
        "#,
        );
}

fn test_path_4(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [patch.crates-io.bar]
                path = 'foo/ba<caret>'
            "#,
        );
        b.dir("foo", |b| {
            b.dir("bar", |_| {});
            b.rust("bar.rs", "");
        });
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [patch.crates-io.bar]
            path = 'foo/bar<caret>'
        "#,
        );
}

fn test_build_path(ctx: &MethodContext<'_>) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [package]
                build = '''bui<caret>'''
            "#,
        );
        b.rust("build.rs", "");
        b.dir("build", |_| {});
    });
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_single_completion_by_tree(
            &tree,
            r#"
            [package]
            build = '''build.rs<caret>'''
        "#,
        );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "CargoTomlPathCompletionTest",
        [
            test_workspace_completion_1,
            test_workspace_completion_2,
            test_path_1,
            test_path_2,
            test_path_3,
            test_path_4,
            test_build_path
        ]
    );
}
