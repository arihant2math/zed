//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsCompletionLiteralSuffixAutoPopupTest.kt

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::util::trim_indent;

const CLASS: &str = "RsCompletionLiteralSuffixAutoPopupTest";

/// The parameters of the test class, `data()`.
const TO_TYPE: [&str; 3] = ["i", "u", "f"];

pub fn register(runner: &mut CorpusRunner) {
    let tests: &[(&str, &str, bool)] = &[
        (
            "test popup is shown when typing literal suffix",
            "
        fn main() {
            let a = 5/*caret*/
        }
    ",
            true,
        ),
        (
            "test popup is shown when typing literal suffix for a negative number",
            "
        fn main() {
            let a = -5/*caret*/
        }
    ",
            true,
        ),
        (
            "test popup is not shown when typing variable name",
            "
        fn main() {
            let a/*caret*/
        }
    ",
            false,
        ),
        (
            "test popup is not shown when referencing a variable",
            "
        fn main() {
            let a = non_existing_/*caret*/
        }
    ",
            false,
        ),
        (
            "test popup is not shown when typing in string literal",
            r#"
        fn main() {
            let a = "b/*caret*/"
        }
    "#,
            false,
        ),
        (
            "test popup is not shown when typing in not closed string literal",
            r#"
        fn main() {
            let a = "b/*caret*/
        }
    "#,
            false,
        ),
        (
            "test popup is not shown when typing in char literal",
            "
        fn main() {
            let a = 'b/*caret*/'
        }
    ",
            false,
        ),
        (
            "test popup is not shown when typing in not closed char literal",
            "
        fn main() {
            let a = 'b/*caret*/
        }
    ",
            false,
        ),
    ];
    for &(name, code, shown) in tests {
        runner.register_method(CLASS, name, move |ctx: &MethodContext<'_>| {
            for to_type in TO_TYPE {
                if shown {
                    check_popup_is_shown_after_typing(ctx, code, to_type);
                } else {
                    check_popup_is_not_shown_after_typing(ctx, code, to_type);
                }
            }
            Ok(())
        });
    }
}

/// `configureAndType(code, toType)`: whether the lookup is shown afterwards.
fn configure_and_type(fixture: &mut TestFixture, code: &str, to_type: &str) -> bool {
    fixture.inline_main(&trim_indent(code));
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| expect_hook(hooks.type_with_auto_popup(db, editor, to_type)))
}

fn check_popup_is_shown_after_typing(ctx: &MethodContext<'_>, code: &str, to_type: &str) {
    ctx.run(|fixture| {
        assert!(
            configure_and_type(fixture, code, to_type),
            "no lookup after typing `{to_type}`"
        );
    });
}

fn check_popup_is_not_shown_after_typing(ctx: &MethodContext<'_>, code: &str, to_type: &str) {
    ctx.run(|fixture| {
        assert!(
            !configure_and_type(fixture, code, to_type),
            "a lookup is shown after typing `{to_type}`"
        );
    });
}
