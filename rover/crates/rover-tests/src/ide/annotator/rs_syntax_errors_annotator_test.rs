//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/RsSyntaxErrorsAnnotatorTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

const CLASS: &str = "RsSyntaxErrorsAnnotatorTest";

/// `unsafe extern` blocks are stable since Rust 1.82 (`unsafe_extern_blocks`).
fn test_unsafe_extern_block(ctx: &MethodContext<'_>) {
    ctx.call_str(
        "checkErrors",
        &[r#"
        extern {}
        extern "C" {}
        unsafe extern {}
        unsafe extern "Rust" {}
    "#],
    );
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(CLASS, "test unsafe extern block", test_unsafe_extern_block);
}
