//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RsExtractEnumVariantTest.kt

use rover_test_harness::harness::check_editor_action;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

use crate::engine::editing::is_editor_action_enabled;

const ACTION_ID: &str = "Rust.RsExtractEnumVariant";

/// `doAvailableTest(before, after)`: `checkEditorAction` of the extract enum variant action.
fn do_available_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let before = call.string(0)?;
    let after = call.string(1)?;
    check_editor_action(&ctx.base(), before, after, ACTION_ID, true);
    Ok(())
}

/// `doUnavailableTest(code)`: the action is disabled at the caret.
fn do_unavailable_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = trim_indent(ctx.call.string(0)?);
    ctx.base().run(|fixture| {
        fixture.inline_main(&code);
        let enabled =
            fixture.with_editor(|db, editor| is_editor_action_enabled(db, editor, ACTION_ID));
        assert!(!expect_hook(enabled), "`{ACTION_ID}` should be disabled");
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsExtractEnumVariantTest",
        "doAvailableTest",
        do_available_test,
    );
    runner.register(
        "RsExtractEnumVariantTest",
        "doUnavailableTest",
        do_unavailable_test,
    );
}
