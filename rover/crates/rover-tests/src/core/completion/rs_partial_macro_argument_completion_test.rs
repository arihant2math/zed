//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsPartialMacroArgumentCompletionTest.kt

use rover_base::openapiext::TestmarkPred;
use rover_ide::completion::{
    RsFullMacroArgumentCompletionProviderTestmarks,
    RsPartialMacroArgumentCompletionProviderTestmarks,
};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported, completion_base};

/// `doTest(code, contains, notContains = emptySet())`: the completion is provided by
/// `RsPartialMacroArgumentCompletionProvider`, never by `RsFullMacroArgumentCompletionProvider`.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let code = call.string(0)?;
    let positional = call.positional();
    let variants = |name: &str, index: usize| -> Result<Vec<&str>, Unsupported> {
        match call.named(name).or_else(|| positional.get(index).copied()) {
            Some(arg) => arg
                .as_strings()
                .ok_or_else(|| Unsupported::new(format!("`{name}` is not literal"))),
            None => Ok(Vec::new()),
        }
    };
    let contains = variants("contains", 1)?;
    let not_contains = variants("notContains", 2)?;
    let base = completion_base(ctx);
    RsPartialMacroArgumentCompletionProviderTestmarks::TOUCHED.check_hit(|| {
        RsFullMacroArgumentCompletionProviderTestmarks::TOUCHED.check_not_hit(|| {
            if !contains.is_empty() {
                base.check_contains_completion(&contains, code);
            }
            if !not_contains.is_empty() {
                base.check_not_contains_completion(&not_contains, code);
            }
        })
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsPartialMacroArgumentCompletionTest", "doTest", do_test);
}
