//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/structure/RsStructureViewModelTest.kt

use rover_test_harness::harness::CONSOLE_FILE_NAME;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use super::rs_structure_view_test_base::do_test_single_action;

/// `doTest(code, expected, fileName)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (code, expected) = (ctx.call.string(0)?, ctx.call.string(1)?);
    let file_name = match ctx.call.named("fileName") {
        Some(arg) => arg
            .as_str()
            .ok_or_else(|| Unsupported("non-literal `fileName`".to_owned()))?,
        None if ctx.call.positional().len() > 2 => ctx.call.string(2)?,
        None => "main.rs",
    };
    do_test_single_action(ctx, code, expected, file_name, |_| {});
    Ok(())
}

/// `doTestForREPL(code, expected)`: `doTest` on the input file of the Rust console.
fn do_test_for_repl_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (code, expected) = (ctx.call.string(0)?, ctx.call.string(1)?);
    do_test_single_action(ctx, code, expected, CONSOLE_FILE_NAME, |_| {});
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsStructureViewModelTest", "doTest", do_test_driver);
    runner.register(
        "RsStructureViewModelTest",
        "doTestForREPL",
        do_test_for_repl_driver,
    );
}
