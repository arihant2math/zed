//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/CargoTomlDependenciesCompletionTest.kt

use rover_test_harness::harness::CargoTomlTestBase;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use rover_toml::completion::crates_io_api::{CrateDescription, with_mocked_crate_search};

const CLASS: &str = "CargoTomlDependenciesCompletionTest";

/// The `vararg crates: Pair<String, String>` of the helpers: the positional pairs from
/// `first` on, as the crates crates.io searches are answered with.
fn crates(ctx: &DriverContext<'_>, first: usize) -> Result<Vec<CrateDescription>, Unsupported> {
    ctx.call
        .positional()
        .into_iter()
        .skip(first)
        .map(|arg| match arg {
            Arg::Pair { first, second } => match (first.as_str(), second.as_str()) {
                (Some(name), Some(version)) => Ok(CrateDescription {
                    name: name.to_owned(),
                    max_version: version.to_owned(),
                }),
                _ => Err(Unsupported::new("a mocked crate is not a pair of strings")),
            },
            _ => Err(Unsupported::new("a mocked crate is not a literal pair")),
        })
        .collect()
}

fn base(ctx: &DriverContext<'_>) -> CargoTomlTestBase {
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
}

fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (before, after) = (ctx.call.string(0)?, ctx.call.string(1)?);
    let crates = crates(ctx, 2)?;
    with_mocked_crate_search(crates, || base(ctx).do_single_completion(before, after));
    Ok(())
}

fn check_no_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let crates = crates(ctx, 1)?;
    with_mocked_crate_search(crates, || base(ctx).check_no_completion(code));
    Ok(())
}

fn check_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (lookup_string, before, after) = (call.string(0)?, call.string(1)?, call.string(2)?);
    let crates = crates(ctx, 3)?;
    let completion_char = match call.named("completionChar") {
        Some(arg) => arg
            .as_char()
            .ok_or_else(|| Unsupported::new("`completionChar` is not a literal char"))?,
        None => '\n',
    };
    with_mocked_crate_search(crates, || {
        base(ctx).check_completion(lookup_string, before, after, completion_char)
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test);
    runner.register(CLASS, "checkNoCompletion", check_no_completion);
    runner.register(CLASS, "checkCompletion", check_completion);
}
