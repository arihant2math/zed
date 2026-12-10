//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/typing/RsQuoteHandlerTest.kt

use rover_test_harness::harness::RsTypingTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsQuoteHandlerTest",
        "checkUnclosedHeuristic",
        check_unclosed_heuristic,
    );
}

/// `checkUnclosedHeuristic(nextLiteral)`.
fn check_unclosed_heuristic(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let next_literal = ctx.call.string(0)?;
    RsTypingTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test_by_text(
            &format!(
                "\n        fn main() {{ let _ = <caret>; let _ = \"{next_literal}\"; }}\n    "
            ),
            &format!(
                "\n        fn main() {{ let _ = \"<caret>\"; let _ = \"{next_literal}\"; }}\n    "
            ),
            '"',
        );
    Ok(())
}
