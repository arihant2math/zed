//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RsIntroduceParameterTest.kt

use rover_test_harness::harness::RsRefactoringTestBase;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use serde_json::json;

fn index_arg(arg: Option<&Arg>, what: &str) -> Result<u64, Unsupported> {
    match arg {
        Some(Arg::Literal { value }) => value.as_u64(),
        _ => None,
    }
    .ok_or_else(|| Unsupported::new(format!("`doTest` without a literal {what}")))
}

/// `doTest(before, expressions, exprTarget, methodTarget, after, replaceAll)`:
/// `checkEditorAction` of `IntroduceParameter` with the target chooser mocked to offer exactly
/// `expressions` and pick the `exprTarget`-th one, the enclosing function chooser picking the
/// `methodTarget`-th function, and all occurrences replaced if `replaceAll` is set.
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
    let target = index_arg(args.get(2).copied(), "expression target")?;
    let method = index_arg(args.get(3).copied(), "method target")?;
    let after = call.string(4)?;
    let replace_all = match call.named("replaceAll").or_else(|| args.get(5).copied()) {
        Some(arg) => arg
            .as_bool()
            .ok_or_else(|| Unsupported::new("`doTest` has a non-literal `replaceAll`"))?,
        None => false,
    };
    let options = json!({
        "expressions": expressions,
        "target": target,
        "method": method,
        "replaceAll": replace_all,
    });
    RsRefactoringTestBase::new("introduce_parameter", options)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(before, after);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsIntroduceParameterTest", "doTest", do_test);
}
