//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/fixes/AddAsyncRecursionAttributeFixTest.kt

use rover_test_harness::file_tree::{FileTree, file_tree};
use rover_test_harness::hooks::{HighlightRequest, expect_hook};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::trim_indent;
use smol_str::SmolStr;

use crate::runconfig::register_toolchain_tests;

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        "AddAsyncRecursionAttributeFixTest",
        &[("test simple", test_simple)],
    );
}

/// `checkFix(fixName, before, after)` with `RsErrorAnnotator` enabled.
fn check_fix(f: &mut ToolchainFixture, fix_name: &str, before: &FileTree, after: &str) {
    let project = f.create(before);
    let file = project.file_with_caret().to_owned();
    f.open_file_in_editor(&file);
    let request = HighlightRequest {
        annotators: vec![SmolStr::new("RsErrorAnnotator")],
        ..HighlightRequest::default()
    };
    let fixture = f.fixture_mut();
    let hooks = fixture.hooks().clone();
    let available = fixture
        .with_editor(|db, editor| expect_hook(hooks.available_intentions(db, editor, &request)));
    let matching = available.iter().filter(|it| *it == fix_name).count();
    assert!(
        matching == 1,
        "Expected a single `{fix_name}` intention, available: {available:?}"
    );
    fixture.with_editor(|db, editor| {
        expect_hook(hooks.apply_intention(db, editor, &request, fix_name))
    });
    assert_eq!(trim_indent(after), fixture.editor().text());
}

fn test_simple(f: &mut ToolchainFixture) {
    let before = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []
            edition = "2018"

            [dependencies]
            async-recursion = "1"
        "#,
        );
        b.dir("src", |b| {
            b.rust(
                "lib.rs",
                r#"
                async fn func() {
                    func().await/*caret*/;
                }
            "#,
            );
        });
    });
    check_fix(
        f,
        "Add `async_recursion` attribute",
        &before,
        r#"
        use async_recursion::async_recursion;

        #[async_recursion]
        async fn func() {
            func().await;
        }
    "#,
    );
}
