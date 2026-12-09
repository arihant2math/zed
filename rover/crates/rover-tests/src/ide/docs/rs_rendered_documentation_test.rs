//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/docs/RsRenderedDocumentationTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "RsRenderedDocumentationTest",
        "test implied shortcut reference link, ignore non-valid rust identifier or path",
        test_implied_shortcut_reference_link_ignore_non_valid_rust_identifier_or_path,
    );
}

fn test_implied_shortcut_reference_link_ignore_non_valid_rust_identifier_or_path(
    ctx: &MethodContext<'_>,
) {
    let bad_variants = ["some.web.site", "foo bar w spaces", "some/path"];
    for s in bad_variants {
        ctx.call_str(
            "doTest",
            &[
                &format!(
                    "
                    /// [{s}]
                    fn main() {{}}
                       //^
                "
                ),
                &format!("<p>[{s}]</p>"),
            ],
        );
    }
}
