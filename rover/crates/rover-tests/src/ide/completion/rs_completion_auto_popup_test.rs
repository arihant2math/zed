//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsCompletionAutoPopupTest.kt

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

const CLASS: &str = "RsCompletionAutoPopupTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        CLASS,
        "checkPopupIsShownAfterTyping",
        check_popup_is_shown_after_typing,
    );
    runner.register(
        CLASS,
        "checkPopupIsNotShownAfterTyping",
        check_popup_is_not_shown_after_typing,
    );
}

/// `configureAndType(code, toType)`: whether the lookup is shown afterwards.
fn configure_and_type(fixture: &mut TestFixture, code: &str, to_type: &str) -> bool {
    fixture.inline_main(&trim_indent(code));
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| expect_hook(hooks.type_with_auto_popup(db, editor, to_type)))
}

/// `checkPopupIsShownAfterTyping(code, toType)`.
fn check_popup_is_shown_after_typing(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let to_type = ctx.call.string(1)?;
    ctx.base().run(|fixture| {
        assert!(
            configure_and_type(fixture, code, to_type),
            "no lookup after typing `{to_type}`"
        );
    });
    Ok(())
}

/// `checkPopupIsNotShownAfterTyping(code, toType)`.
fn check_popup_is_not_shown_after_typing(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let to_type = ctx.call.string(1)?;
    ctx.base().run(|fixture| {
        assert!(
            !configure_and_type(fixture, code, to_type),
            "a lookup is shown after typing `{to_type}`"
        );
    });
    Ok(())
}
