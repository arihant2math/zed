//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/navigation/goto/RsGotoSuperHandlerTest.kt

use rover_test_harness::harness::{check_caret_move, perform_editor_action};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

/// `checkNavigation(code)`: `checkCaretMove` of the Rust `GOTO_SUPER` handler.
fn check_navigation(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    check_caret_move(&ctx.base(), code, |fixture| {
        perform_editor_action(fixture, "GotoSuperMethod")
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsGotoSuperHandlerTest",
        "checkNavigation",
        check_navigation,
    );
}
