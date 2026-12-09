//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/RsUndoAfterTypingInMacroTest.kt

use rover_test_harness::harness::perform_editor_action;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::markers::replace_caret_marker;
use rover_test_harness::register_ported;
use rover_test_harness::util::trim_indent;

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsUndoAfterTypingInMacroTest",
        [test_typing_in_a_macro_can_be_undone_with_single_undo_action_invocation]
    );
}

fn test_typing_in_a_macro_can_be_undone_with_single_undo_action_invocation(
    ctx: &MethodContext<'_>,
) {
    let code = trim_indent(
        r#"
            macro_rules! foo {
                ($ i:item) => {$ i};
            }
            foo! {
                fn foo() {
                    /*caret*/
                }
            }
        "#,
    );
    ctx.run(|fixture| {
        fixture.inline_main(&code);
        let hooks = fixture.hooks().clone();
        for c in "bar".chars() {
            fixture.with_editor(|db, editor| {
                expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])))
            });
            fixture.commit_editor();
            fixture.update_macro_expansions();
        }
        perform_editor_action(fixture, "$Undo");
        fixture.check_result(&replace_caret_marker(&code));
    });
}
