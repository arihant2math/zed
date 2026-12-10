//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsTraitMethodCompletionTest.kt

use std::sync::Arc;

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsTraitMethodCompletionTest", "doTest", do_test_driver);
}

/// `doTest(before, after, importOutOfScopeItems = true)`: a single completion with
/// `importOutOfScopeItems` set for its duration.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let import_out_of_scope_items = match call
        .named("importOutOfScopeItems")
        .or_else(|| call.positional().get(2).copied())
    {
        Some(arg) => arg.as_bool().ok_or_else(|| {
            Unsupported::new("`doTest` has a non-literal `importOutOfScopeItems`")
        })?,
        None => true,
    };
    let mut config = ctx.config.clone();
    config
        .set_up
        .push(Arc::new(move |fixture: &mut TestFixture| {
            fixture
                .code_insight_settings()
                .write()
                .import_out_of_scope_items = import_out_of_scope_items;
        }));
    RsCompletionTestBase::new()
        .with_config(config)
        .named(&ctx.method.name)
        .do_single_completion(call.string(0)?, call.string(1)?);
    Ok(())
}
