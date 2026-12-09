//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/DocsLoweringTest.kt

use rover_core::macros::docs_lowering::DocsLoweringExt;
use rover_syntax::parser::create_rust_psi_builder;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::util::trim_indent;

fn do_test(code: &str, expected: &str) {
    let (expanded, _) = create_rust_psi_builder(&trim_indent(code))
        .lower_doc_comments()
        .expect("No doc comments in the source");
    assert_eq!(trim_indent(expected) + "\n", expanded);
}

/// `doTest(code, expected)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    do_test(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("DocsLoweringTest", "doTest", do_test_driver);
    runner.register_ported(
        "DocsLoweringTest",
        "test non-printable character",
        test_non_printable_character,
    );
}

fn test_non_printable_character(ctx: &MethodContext<'_>) {
    ctx.call_str(
        "doTest",
        &[
            "\n        /// \u{1}\n    ",
            "\n        #[doc=\" \\u{1}\"]\n    ",
        ],
    );
}
