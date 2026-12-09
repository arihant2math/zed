//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RsIntroduceConstantTest.kt

use rover_test_harness::harness::RsRefactoringTestBase;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use serde_json::json;

/// `doTest(before, candidate, targetCandidate, after, expression, replaceAll)`:
/// `checkEditorAction` of `IntroduceConstant` with the target chooser answering with the
/// expression whose text is `expression` (the first one by default), all occurrences replaced
/// if `replaceAll` is set, and the insertion point chooser required to offer exactly
/// `candidate` and answering with the `targetCandidate`-th one.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let args = call.positional();
    let before = call.string(0)?;
    let candidates = args
        .get(1)
        .and_then(|arg| arg.as_strings())
        .ok_or_else(|| Unsupported::new("`doTest` without literal insertion candidates"))?;
    let target = match args.get(2) {
        Some(Arg::Literal { value }) => value.as_u64(),
        _ => None,
    }
    .ok_or_else(|| Unsupported::new("`doTest` without a literal target candidate"))?;
    let after = call.string(3)?;
    let expression = match call.named("expression").or_else(|| args.get(4).copied()) {
        None
        | Some(Arg::Literal {
            value: serde_json::Value::Null,
        }) => None,
        Some(arg) => Some(
            arg.as_str()
                .ok_or_else(|| Unsupported::new("`doTest` has a non-literal `expression`"))?,
        ),
    };
    let replace_all = match call.named("replaceAll").or_else(|| args.get(5).copied()) {
        Some(arg) => arg
            .as_bool()
            .ok_or_else(|| Unsupported::new("`doTest` has a non-literal `replaceAll`"))?,
        None => false,
    };
    let options = json!({
        "candidates": candidates,
        "target": target,
        "expression": expression,
        "replaceAll": replace_all,
    });
    RsRefactoringTestBase::new("introduce_constant", options)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(before, after);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsIntroduceConstantTest", "doTest", do_test);
}
