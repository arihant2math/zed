//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsMacroBracketCompletionTest.kt

use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported, completion_base};

const MACRO_PLACEHOLDER: &str = "%macro_definition%";

/// `doTest(before, after)`: `doSingleCompletion` with a `macro_rules!` and a macro 2.0
/// definition of `foo` in place of the placeholder.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (before, after) = (ctx.call.string(0)?, ctx.call.string(1)?);
    let base = completion_base(ctx);
    for macro_definition in ["macro_rules! foo { () => {}; }", "macro foo() {}"] {
        base.do_single_completion(
            &before.replace(MACRO_PLACEHOLDER, macro_definition),
            &after.replace(MACRO_PLACEHOLDER, macro_definition),
        );
    }
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsMacroBracketCompletionTest", "doTest", do_test);
}
