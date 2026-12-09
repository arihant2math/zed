//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RsImportOptimizerTest.kt

use rover_test_harness::harness::check_editor_action;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

/// `doTest(code, expected)` and `checkNotChanged(code)`: `checkEditorAction` of
/// `OptimizeImports`.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let code = call.string(0)?;
    let expected = match call.callee.as_str() {
        "doTest" => call.string(1)?,
        _ => code,
    };
    check_editor_action(&ctx.base(), code, expected, "OptimizeImports", true);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsImportOptimizerTest", "doTest", do_test);
    runner.register("RsImportOptimizerTest", "checkNotChanged", do_test);
}
