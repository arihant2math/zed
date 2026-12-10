//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsKeywordCompletionContributorTest.kt

use rover_ide::completion::RsKeywordCompletionContributor;
use rover_test_harness::json_runner::{
    Arg, CorpusRunner, DriverContext, Unsupported, completion_base,
};

const CLASS: &str = "RsKeywordCompletionContributorTest";

/// The lookup strings of a string, a `listOf(...)` of strings or `CONDITION_KEYWORDS`.
fn lookup_strings(arg: Option<&Arg>) -> Result<Vec<&str>, Unsupported> {
    match arg {
        Some(arg) if arg.symbol_name() == Some("CONDITION_KEYWORDS") => {
            Ok(RsKeywordCompletionContributor::CONDITION_KEYWORDS.to_vec())
        }
        Some(arg) => arg
            .as_strings()
            .ok_or_else(|| Unsupported::new(format!("lookup strings are not literal: {arg:?}"))),
        None => Err(Unsupported::new("no lookup strings")),
    }
}

/// `checkCompletionWithLiveTemplate(lookupStrings, before, toType, after)`: the completion of
/// every lookup string, with `/*lookup*/` in `after` replaced by it.
fn check_completion_with_live_template(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let lookup_strings = lookup_strings(call.positional().first().copied())?;
    let (before, to_type, after) = (call.string(1)?, call.string(2)?, call.string(3)?);
    let base = completion_base(ctx);
    for lookup_string in lookup_strings {
        base.check_completion_with_live_template(
            lookup_string,
            before,
            to_type,
            &after.replace("/*lookup*/", lookup_string),
        );
    }
    Ok(())
}

/// `checkNotContainsCompletion(variants, code)`, whose variants may be `CONDITION_KEYWORDS`.
fn check_not_contains_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let variants = lookup_strings(call.positional().first().copied())?;
    completion_base(ctx).check_not_contains_completion(&variants, call.string(1)?);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        CLASS,
        "checkCompletionWithLiveTemplate",
        check_completion_with_live_template,
    );
    runner.register(
        CLASS,
        "checkNotContainsCompletion",
        check_not_contains_completion,
    );
}
