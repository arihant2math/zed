//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/actions/RsMoveLeftRightHandlerTest.kt

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::check_editor_action_in;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};

const CLASS: &str = "RsMoveLeftRightHandlerTest";

/// `doRightLeftTest(before, after)`: moving right turns `before` into `after`, moving back
/// left restores `before`.
fn do_right_left_test(fixture: &mut TestFixture, before: &str, after: &str) {
    do_move_right_test(fixture, before, after);
    do_move_left_test(fixture, after, before);
}

fn test_format_macros(ctx: &MethodContext<'_>) {
    ctx.base().run(|fixture| {
        for macros in ["println", "info"] {
            do_right_left_test(
                fixture,
                &format!(
                    r#"
                    fn main() {{
                        !{macros}("{{}} {{}}", 123/*caret*/, "foo");
                    }}
                "#
                ),
                &format!(
                    r#"
                    fn main() {{
                        !{macros}("{{}} {{}}", "foo", 123/*caret*/);
                    }}
                "#
                ),
            );
        }
    });
}

fn check_action(
    ctx: &DriverContext<'_>,
    action: fn(&mut TestFixture, &str, &str),
) -> Result<(), Unsupported> {
    let (before, after) = (ctx.call.string(0)?, ctx.call.string(1)?);
    ctx.base().run(|fixture| action(fixture, before, after));
    Ok(())
}

fn do_move_left_test(fixture: &mut TestFixture, before: &str, after: &str) {
    check_editor_action_in(fixture, before, after, "MoveElementLeft", true);
}

fn do_move_right_test(fixture: &mut TestFixture, before: &str, after: &str) {
    check_editor_action_in(fixture, before, after, "MoveElementRight", true);
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doRightLeftTest", |ctx| {
        check_action(ctx, do_right_left_test)
    });
    runner.register(CLASS, "doMoveRightTest", |ctx| {
        check_action(ctx, do_move_right_test)
    });
    runner.register(CLASS, "doMoveLeftTest", |ctx| {
        check_action(ctx, do_move_left_test)
    });
    runner.register_ported(CLASS, "test format macros", test_format_macros);
}
