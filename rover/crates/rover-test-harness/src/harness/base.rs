//! Checks shared by the test bases: text and file comparisons around an action, caret moves and
//! editor actions.

use crate::file_tree::file_tree_from_text;
use crate::fixture::{RsTestBase, TestFixture};
use crate::golden::GoldenDir;
use crate::hooks::expect_hook;
use crate::markers::replace_caret_marker;
use crate::util::trim_indent;

/// `checkByText(before, after) { action }`: configures `before`, runs `action` and checks the
/// editor against `after`.
#[track_caller]
pub fn check_by_text(
    fixture: &mut TestFixture,
    before: &str,
    after: &str,
    file_name: &str,
    action: impl FnOnce(&mut TestFixture),
) {
    fixture.inline_file(before, file_name);
    action(fixture);
    fixture.unwrap_test_wrapping();
    fixture.check_result(&replace_caret_marker(after));
}

/// `checkByFile { action }`: configures the golden file `<name>.rs` of `data_path`, runs
/// `action` and checks the editor against `<name>_after.rs`, ignoring trailing whitespace.
#[track_caller]
pub fn check_by_file(
    fixture: &mut TestFixture,
    data_path: &str,
    test_name: &str,
    action: impl FnOnce(&mut TestFixture),
) {
    let case = GoldenDir::new(data_path).case(test_name);
    let after = GoldenDir::new(data_path).case(&format!("{}_after", case.name()));
    fixture.configure_by_text_named(&format!("{}.rs", case.name()), &case.load("rs"));
    action(fixture);
    fixture.check_result_stripping_trailing_spaces(&after.load("rs"));
}

/// `checkByTextWithLiveTemplate(before, after, toType) { action }`: like [`check_by_text`], but
/// `action` must start a live template, which typing `to_type` finishes.
#[track_caller]
pub fn check_by_text_with_live_template(
    fixture: &mut TestFixture,
    before: &str,
    after: &str,
    to_type: &str,
    file_name: &str,
    action: impl FnOnce(&mut TestFixture),
) {
    check_by_text(fixture, before, after, file_name, |fixture| {
        action(fixture);
        assert!(
            fixture.editor().template_state().is_some(),
            "no template is running after the action"
        );
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, to_type)));
        assert!(
            fixture.editor().template_state().is_none(),
            "the template is still running after typing {to_type:?}"
        );
    });
}

/// `checkCaretMove(code) { action }`: configures `code` with the caret at `/*caret_before*/`,
/// runs `action` and checks that the text is unchanged and the caret is at `/*caret_after*/`.
#[track_caller]
pub fn check_caret_move(base: &RsTestBase, code: &str, action: impl Fn(&mut TestFixture)) {
    base.run(|fixture| {
        fixture.inline_main(
            &code
                .replace("/*caret_before*/", "<caret>")
                .replace("/*caret_after*/", ""),
        );
        action(fixture);
        fixture.check_result(
            &code
                .replace("/*caret_after*/", "<caret>")
                .replace("/*caret_before*/", ""),
        );
    });
}

/// `myFixture.performEditorAction(actionId)`, a command the undo manager records; `$Undo` and
/// `$Redo` act on the undo history of the editor.
#[track_caller]
pub fn perform_editor_action(fixture: &mut TestFixture, action_id: &str) {
    match action_id {
        "$Undo" => fixture.undo(),
        "$Redo" => fixture.redo(),
        _ => {
            let hooks = fixture.hooks().clone();
            fixture.execute_command(None, |fixture| {
                fixture.with_editor(|db, editor| {
                    expect_hook(hooks.perform_editor_action(db, editor, action_id))
                })
            });
        }
    }
}

/// `checkEditorAction`: multi-file fixtures with `//-` are checked as directories.
#[track_caller]
pub fn check_editor_action(
    base: &RsTestBase,
    before: &str,
    after: &str,
    action_id: &str,
    trim: bool,
) {
    base.run(|fixture| check_editor_action_in(fixture, before, after, action_id, trim));
}

/// [`check_editor_action`] in an existing fixture, for tests checking several actions.
#[track_caller]
pub fn check_editor_action_in(
    fixture: &mut TestFixture,
    before: &str,
    after: &str,
    action_id: &str,
    trim: bool,
) {
    let trim_if_needed = |text: &str| {
        if trim {
            trim_indent(text)
        } else {
            text.to_owned()
        }
    };
    let perform = |fixture: &mut TestFixture| perform_editor_action(fixture, action_id);
    if before.contains("//-") {
        fixture.configure_by_file_tree(before);
        perform(fixture);
        fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
    } else {
        check_by_text(
            fixture,
            &trim_if_needed(before),
            &trim_if_needed(after),
            "main.rs",
            perform,
        );
    }
}
