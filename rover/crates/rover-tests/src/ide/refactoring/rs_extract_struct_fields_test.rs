//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RsExtractStructFieldsTest.kt

use rover_test_harness::harness::RsRefactoringTestBase;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;
use serde_json::json;

use crate::engine::editing::is_editor_action_enabled;

const ACTION_ID: &str = "Rust.RsExtractStructFields";

/// `doAvailableTest(before, structName, selected, after)`: `checkEditorAction` of the extract
/// struct fields action with the struct member chooser mocked to select the fields whose
/// argument identifier is in `selected` and the struct name dialog answering `structName`.
fn do_available_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let before = call.string(0)?;
    let struct_name = call.string(1)?;
    let selected = call
        .positional()
        .get(2)
        .and_then(|it| it.as_strings())
        .ok_or_else(|| Unsupported::new("`doAvailableTest` needs the selected fields"))?;
    let after = call.string(3)?;
    let options = json!({
        "name": struct_name,
        "selected": selected,
    });
    RsRefactoringTestBase::new("extract_struct_fields", options)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(before, after);
    Ok(())
}

/// `doUnavailableTest(code)`: `launchAnAction(ACTION_ID, shouldBeEnabled = false)` at the caret.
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
        "RsExtractStructFieldsTest",
        "doAvailableTest",
        do_available_test,
    );
    runner.register(
        "RsExtractStructFieldsTest",
        "doUnavailableTest",
        do_unavailable_test,
    );
}
