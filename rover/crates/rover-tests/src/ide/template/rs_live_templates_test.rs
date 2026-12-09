//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/template/RsLiveTemplatesTest.kt

use rover_test_harness::harness::check_editor_action;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "RsLiveTemplatesTest";

/// `IdeActions.ACTION_EXPAND_LIVE_TEMPLATE_BY_TAB`.
const ACTION_EXPAND_LIVE_TEMPLATE_BY_TAB: &str = "ExpandLiveTemplateByTab";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "expandSnippet", expand_snippet_driver);
    runner.register(CLASS, "noSnippet", no_snippet_driver);
}

fn expand_snippet(ctx: &DriverContext<'_>, before: &str, after: &str) {
    check_editor_action(
        &ctx.base(),
        before,
        after,
        ACTION_EXPAND_LIVE_TEMPLATE_BY_TAB,
        true,
    );
}

/// `expandSnippet(before, after)`.
fn expand_snippet_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    expand_snippet(ctx, ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

/// `noSnippet(code)`: expanding a live template leaves `code` unchanged.
fn no_snippet_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    expand_snippet(ctx, code, code);
    Ok(())
}
