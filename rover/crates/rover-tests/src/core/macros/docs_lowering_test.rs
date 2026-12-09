//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/DocsLoweringTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

pub fn register(runner: &mut CorpusRunner) {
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
