//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/RsAsyncNonMoveClosureWithParametersTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

/// Async closures are stable since Rust 1.85, and rustc no longer reports E0708 for non-`move`
/// async closures with parameters.
fn test_e0708_async_non_move_closure_with_parameters(ctx: &MethodContext<'_>) {
    ctx.call_str(
        "checkByText",
        &["
        fn main() {
            let add_one = async |num: u8| {
                num + 1
            };
        }
    "],
    );
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "RsAsyncNonMoveClosureWithParametersTest",
        "test E0708 async non-move closure with parameters",
        test_e0708_async_non_move_closure_with_parameters,
    );
}
