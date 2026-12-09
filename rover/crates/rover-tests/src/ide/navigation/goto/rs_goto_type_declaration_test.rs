//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/navigation/goto/RsGotoTypeDeclarationTest.kt

use rover_test_harness::harness::{check_caret_move, perform_editor_action};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

/// `doTest(code)`: `checkCaretMove` of `GotoTypeDeclaration`.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    check_caret_move(&ctx.base(), code, |fixture| {
        perform_editor_action(fixture, "GotoTypeDeclaration")
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsGotoTypeDeclarationTest", "doTest", do_test);
}
