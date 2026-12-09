//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/ConvertToNamedFieldsRefactoringTest.kt

use rover_test_harness::harness::perform_editor_action;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::markers::replace_caret_marker;
use rover_test_harness::util::trim_indent;

use crate::engine::editing::is_editor_action_enabled;

const ACTION_ID: &str = "Rust.RsConvertToNamedFields";

/// `doAvailableTest(before, after)`: launches the convert to named fields action at the caret
/// of `before`, which must be enabled, and checks the result against `after`.
fn do_available_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let before = trim_indent(ctx.call.string(0)?);
    let after = trim_indent(ctx.call.string(1)?);
    assert!(
        before.contains("/*caret*/") || before.contains("<caret>"),
        "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
    );
    ctx.base().run(|fixture| {
        fixture.inline_main(&before);
        let enabled =
            fixture.with_editor(|db, editor| is_editor_action_enabled(db, editor, ACTION_ID));
        assert!(expect_hook(enabled), "`{ACTION_ID}` should be enabled");
        perform_editor_action(fixture, ACTION_ID);
        fixture.check_result(&replace_caret_marker(&after));
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "ConvertToNamedFieldsRefactoringTest",
        "doAvailableTest",
        do_available_test,
    );
}
