//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/LocalCargoTomlCompletionTestBase.kt

use indexmap::IndexMap;
use rover_test_harness::fixture::TestConfig;
use rover_test_harness::harness::{CargoTomlTestBase, RsCompletionTestBase};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_toml::crates::local::CargoRegistryCrate;

use crate::toml::crates::{mocked_crates, with_mocked_crates};

const CLASS: &str = "LocalCargoTomlCompletionTestBase";

/// A `Cargo.toml` completion test run with the crates local index enabled and mocked with
/// `crates`.
pub(super) fn local_base(
    config: &TestConfig,
    name: &str,
    crates: IndexMap<String, CargoRegistryCrate>,
) -> CargoTomlTestBase {
    CargoTomlTestBase::new()
        .with_config(with_mocked_crates(config.clone(), crates))
        .named(name)
}

fn base(ctx: &DriverContext<'_>, skip: usize) -> Result<CargoTomlTestBase, Unsupported> {
    Ok(local_base(
        &ctx.config,
        &ctx.method.name,
        mocked_crates(ctx, skip)?,
    ))
}

fn do_single_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (code, after) = (ctx.call.string(0)?, ctx.call.string(1)?);
    base(ctx, 2)?.do_single_completion(code, after);
    Ok(())
}

fn check_no_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    base(ctx, 1)?.check_no_completion(code);
    Ok(())
}

fn check_not_contains_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (variant, code) = (ctx.call.string(0)?, ctx.call.string(1)?);
    base(ctx, 2)?.check_not_contains_completion(&[variant], code);
    Ok(())
}

fn do_first_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (before, after) = (ctx.call.string(0)?, ctx.call.string(1)?);
    base(ctx, 2)?.do_first_completion(before, after);
    Ok(())
}

fn check_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (lookup_string, before, after) = (call.string(0)?, call.string(1)?, call.string(2)?);
    let completion_char = match call.named("completionChar") {
        Some(arg) => arg
            .as_char()
            .ok_or_else(|| Unsupported::new("`completionChar` is not a literal char"))?,
        None => '\n',
    };
    base(ctx, 3)?.check_completion(lookup_string, before, after, completion_char);
    Ok(())
}

/// `completeBasic(code, expected, crates...)`: the lookup strings of basic completion in
/// `Cargo.toml` are exactly `expected`, in order.
fn complete_basic(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let expected = ctx
        .call
        .positional()
        .get(1)
        .and_then(|it| it.as_strings())
        .ok_or_else(|| Unsupported::new("`completeBasic` without a literal list of variants"))?;
    base(ctx, 2)?.run(|fixture| {
        fixture.configure_by_text_named("Cargo.toml", code);
        let actual = RsCompletionTestBase::complete_basic(fixture)
            .expect("completeBasic returned null: the only variant was inserted");
        assert_eq!(expected, actual);
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doSingleCompletion", do_single_completion);
    runner.register(CLASS, "checkNoCompletion", check_no_completion);
    runner.register(
        CLASS,
        "checkNotContainsCompletion",
        check_not_contains_completion,
    );
    runner.register(CLASS, "doFirstCompletion", do_first_completion);
    runner.register(CLASS, "checkCompletion", check_completion);
    runner.register(CLASS, "completeBasic", complete_basic);
}
