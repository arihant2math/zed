//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsLiteralSuffixCompletionProviderTest.kt

use rover_core::types::ty::{TyFloat, TyInteger};
use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::kotlin_dsl::parse_lambda;

/// `possibleCompletions(prefix)`: every literal suffix, alone and after `prefix`.
fn possible_completions(prefix: &str) -> Vec<String> {
    let suffixes: Vec<&str> = TyInteger::NAMES
        .iter()
        .chain(&TyFloat::NAMES)
        .copied()
        .collect();
    suffixes
        .iter()
        .map(|it| (*it).to_owned())
        .chain(suffixes.iter().map(|it| format!("{prefix}{it}")))
        .collect()
}

/// `checkNotContainsCompletion(possibleCompletions(prefix), code)`.
fn check_not_contains_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let variants = parse_lambda(ctx.call.code(0)?)?;
    let prefix = match variants.as_slice() {
        [chain] => match chain.as_slice() {
            [call] if call.name == "possibleCompletions" => call.string(0)?,
            _ => return Err(Unsupported::new("completion variants are not literal")),
        },
        _ => return Err(Unsupported::new("completion variants are not literal")),
    };
    let variants = possible_completions(prefix);
    let variants: Vec<&str> = variants.iter().map(String::as_str).collect();
    RsCompletionTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_not_contains_completion(&variants, ctx.call.string(1)?);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_non_literal(
        "RsLiteralSuffixCompletionProviderTest",
        "checkNotContainsCompletion",
        check_not_contains_completion,
    );
}
