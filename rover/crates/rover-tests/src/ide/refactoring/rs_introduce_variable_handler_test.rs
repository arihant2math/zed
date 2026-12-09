//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RsIntroduceVariableHandlerTest.kt

use rover_test_harness::harness::RsRefactoringTestBase;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use serde_json::json;

/// `doTest(before, expressions, target, after, replaceAll)`: `checkEditorAction` of
/// `IntroduceVariable` with the target chooser mocked to offer exactly `expressions` and pick
/// the `target`-th one, replacing all occurrences if `replaceAll` is set.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let args = call.positional();
    let before = call.string(0)?;
    let expressions = match args.get(1) {
        Some(Arg::Call { callee, args }) if callee == "emptyList" && args.is_empty() => Vec::new(),
        Some(arg) => arg
            .as_strings()
            .ok_or_else(|| Unsupported::new(format!("unsupported expressions {arg:?}")))?,
        None => return Err(Unsupported::new("`doTest` without expressions")),
    };
    let target = match args.get(2) {
        Some(Arg::Literal { value }) => value.as_u64(),
        _ => None,
    }
    .ok_or_else(|| Unsupported::new("`doTest` without a target index"))?;
    let after = call.string(3)?;
    let replace_all = call.named_bool("replaceAll").unwrap_or(false);
    let options = json!({
        "expressions": expressions,
        "target": target,
        "replaceAll": replace_all,
    });
    RsRefactoringTestBase::new("introduce_variable", options)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(before, after);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsIntroduceVariableHandlerTest", "doTest", do_test);
}
