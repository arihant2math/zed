//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/suggested/RsChangeSignatureSuggestedRefactoringTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext, Unsupported};
use rover_test_harness::kotlin_dsl::parse_lambda;
use rover_test_harness::suggested_refactoring::SuggestedRefactoringCheck;

const CLASS: &str = "RsChangeSignatureSuggestedRefactoringTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register_method(CLASS, "test default value only parameter", |ctx| {
        with_mocked_default_values(ctx, &["42"])
    });
    runner.register_method(CLASS, "test default value multiple parameters", |ctx| {
        with_mocked_default_values(ctx, &["1", "3"])
    });
}

/// `withMockedDefaultValues(expressions) { doTestChangeSignature(...) }`: the parameters added
/// by the change signature get the expressions `expressions`, by index.
fn with_mocked_default_values(
    ctx: &MethodContext<'_>,
    expressions: &[&str],
) -> Result<(), Unsupported> {
    let [call] = ctx.method.calls.as_slice() else {
        return Err(Unsupported::new(
            "expected a single `withMockedDefaultValues` call",
        ));
    };
    let body = parse_lambda(call.code(1)?)?;
    let [chain] = body.as_slice() else {
        return Err(Unsupported::new("expected a single statement"));
    };
    let [check] = chain.as_slice() else {
        return Err(Unsupported::new("expected a single check"));
    };
    let check = SuggestedRefactoringCheck::from_kotlin(check)?;
    let expressions: Vec<String> = expressions.iter().map(|it| (*it).to_owned()).collect();
    check.run(&ctx.base(), Some(&expressions));
    Ok(())
}
