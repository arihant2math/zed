//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsCompletionTabOutTest.kt

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::{RsCompletionTestBase, perform_editor_action};
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::markers::{CARET_COMMENT_MARKER, has_caret_marker};
use rover_test_harness::util::trim_indent;

const CLASS: &str = "RsCompletionTabOutTest";

/// `IdeActions.ACTION_BRACE_OR_QUOTE_OUT`.
const ACTION_BRACE_OR_QUOTE_OUT: &str = "BraceOrQuoteOut";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTestCompleteTabOut", do_test_complete_tab_out);
    runner.register_ported(CLASS, "test type open brace", test_type_open_brace);
    runner.register_ported(
        CLASS,
        "test type open brace and quotes",
        test_type_open_brace_and_quotes,
    );
    runner.register_ported(
        CLASS,
        "test complete function and variable",
        test_complete_function_and_variable,
    );
}

#[track_caller]
fn type_(fixture: &mut TestFixture, text: &str) {
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, text)));
}

#[track_caller]
fn complete(fixture: &mut TestFixture) {
    RsCompletionTestBase::complete_basic(fixture);
}

#[track_caller]
fn tab_out(fixture: &mut TestFixture) {
    perform_editor_action(fixture, ACTION_BRACE_OR_QUOTE_OUT);
}

/// `configureByText`: `InlineFile(text.trimIndent()).withCaret()`.
#[track_caller]
fn configure_by_text(fixture: &mut TestFixture, text: &str) {
    fixture.configure_by_text(text);
    assert!(
        has_caret_marker(text),
        "Please, add `/*caret*/` or `<caret>` marker to\n{}",
        trim_indent(text)
    );
}

#[track_caller]
fn check_result(fixture: &mut TestFixture, code: &str) {
    assert!(code.contains(CARET_COMMENT_MARKER));
    fixture.check_result(&trim_indent(code));
}

fn do_test_complete_tab_out(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (before, after) = (ctx.call.string(0)?, ctx.call.string(1)?);
    ctx.base().run(|fixture| {
        configure_by_text(fixture, before);
        complete(fixture);
        tab_out(fixture);
        check_result(fixture, after);
    });
    Ok(())
}

fn test_type_open_brace(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        configure_by_text(
            fixture,
            r#"
            fn main() {
                func/*caret*/
            }
            "#,
        );
        type_(fixture, "(");
        tab_out(fixture);
        check_result(
            fixture,
            r#"
            fn main() {
                func()/*caret*/
            }
            "#,
        );
    });
}

fn test_type_open_brace_and_quotes(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        configure_by_text(
            fixture,
            r#"
            fn main() {
                func/*caret*/
            }
            "#,
        );
        type_(fixture, "(");
        type_(fixture, "\"");
        tab_out(fixture);
        tab_out(fixture);
        check_result(
            fixture,
            r#"
            fn main() {
                func("")/*caret*/
            }
            "#,
        );
    });
}

fn test_complete_function_and_variable(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        configure_by_text(
            fixture,
            r#"
            fn main() {
                let foo = 1;
                fu/*caret*/
            }
            fn func(s: i32) {}
            "#,
        );
        complete(fixture);
        type_(fixture, "fo");
        complete(fixture);
        tab_out(fixture);
        check_result(
            fixture,
            r#"
            fn main() {
                let foo = 1;
                func(foo)/*caret*/
            }
            fn func(s: i32) {}
            "#,
        );
    });
}
