//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/navigation/goto/RsGotoImplementationsTest.kt

use rover_test_harness::harness::check_editor_action;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

/// `doSingleTargetTest(before, after)`: `checkEditorAction` of `GotoImplementation`.
fn do_single_target_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let before = ctx.call.string(0)?;
    let after = ctx.call.string(1)?;
    check_editor_action(&ctx.base(), before, after, "GotoImplementation", true);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsGotoImplementationsTest",
        "doSingleTargetTest",
        do_single_target_test,
    );
}
