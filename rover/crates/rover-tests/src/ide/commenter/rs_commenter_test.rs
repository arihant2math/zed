//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/commenter/RsCommenterTest.kt

use rover_test_harness::harness::{check_editor_action, check_editor_action_in};
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{Call, CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "RsCommenterTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkEditorAction", check_editor_action_driver);
    runner.register_non_literal(CLASS, "checkOption", check_option_driver);
}

/// The id of an `IdeActions` constant.
fn action_id(call: &Call, index: usize) -> Result<&'static str, Unsupported> {
    let symbol = call
        .positional()
        .get(index)
        .and_then(|it| it.symbol_name())
        .ok_or_else(|| Unsupported::new("the action is not an `IdeActions` constant"))?;
    match symbol.strip_prefix("IdeActions.").unwrap_or(symbol) {
        "ACTION_COMMENT_LINE" => Ok("CommentByLineComment"),
        "ACTION_COMMENT_BLOCK" => Ok("CommentByBlockComment"),
        "ACTION_EDITOR_ENTER" => Ok("EditorEnter"),
        other => Err(Unsupported::new(format!("unknown action `{other}`"))),
    }
}

fn trim_indent(call: &Call) -> bool {
    call.named_bool("trimIndent").unwrap_or(true)
}

/// `checkEditorAction(before, after, actionId, trimIndent)`.
fn check_editor_action_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    check_editor_action(
        &ctx.base(),
        call.string(0)?,
        call.string(1)?,
        action_id(call, 2)?,
        trim_indent(call),
    );
    Ok(())
}

/// `checkOption(settings()::LINE_COMMENT_ADD_SPACE, before, afterOn, afterOff, actionId,
/// trimIndent)`: the action with the option on, then off.
fn check_option_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    if call.code(0)? != "settings()::LINE_COMMENT_ADD_SPACE" {
        return Err(Unsupported::new("unknown code style option"));
    }
    let before = call.string(1)?;
    let after_on = call.string(2)?;
    let after_off = call.string(3)?;
    let action_id = action_id(call, 4)?;
    let trim = trim_indent(call);
    ctx.base().run(|fixture| {
        let hooks = fixture.hooks().clone();
        expect_hook(hooks.set_line_comment_add_space(fixture.db(), true));
        check_editor_action_in(fixture, before, after_on, action_id, trim);
        expect_hook(hooks.set_line_comment_add_space(fixture.db(), false));
        check_editor_action_in(fixture, before, after_off, action_id, trim);
    });
    Ok(())
}
