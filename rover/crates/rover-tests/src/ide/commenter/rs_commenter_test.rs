//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/commenter/RsCommenterTest.kt

use rover_test_harness::harness::check_editor_action;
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
    call.string(3)?;
    let action_id = action_id(call, 4)?;
    // `LINE_COMMENT_ADD_SPACE` is on by default for Rust.
    check_editor_action(&ctx.base(), before, after_on, action_id, trim_indent(call));
    Err(Unsupported::new(
        "the `LINE_COMMENT_ADD_SPACE` code style option cannot be turned off in the engine",
    ))
}
