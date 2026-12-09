//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/actions/RsMoveLeftRightHandlerTest.kt

use rover_test_harness::harness::check_editor_action;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

/// `doRightLeftTest(before, after)`: moving right turns `before` into `after`, moving back
/// left restores `before`.
fn do_right_left_test(ctx: &MethodContext<'_>, before: &str, after: &str) {
    let base = ctx.base();
    check_editor_action(&base, before, after, "MoveElementRight", true);
    check_editor_action(&base, after, before, "MoveElementLeft", true);
}

fn test_format_macros(ctx: &MethodContext<'_>) {
    for macros in ["println", "info"] {
        do_right_left_test(
            ctx,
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
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "RsMoveLeftRightHandlerTest",
        "test format macros",
        test_format_macros,
    );
}
