//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/intentions/FlipBinaryExpressionIntentionTest.kt

use rover_ide::intentions::flip_binary_expression_intention::FlipBinaryExpressionIntention;
use rover_syntax::generated::SyntaxKind;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

fn do_test(ctx: &MethodContext<'_>, op: &str) {
    let flipped_op = FlipBinaryExpressionIntention::flipped_op(op);
    let before = format!(
        "
            fn test(x: i32, y: i32) {{
                x /*caret*/{op} y;
            }}
        "
    );
    let after = format!(
        "
            fn test(x: i32, y: i32) {{
                y /*caret*/{flipped_op} x;
            }}
        "
    );
    ctx.call_str("doAvailableTest", &[&before, &after]);
}

fn test_all_available_operators(ctx: &MethodContext<'_>) {
    let operators = FlipBinaryExpressionIntention::COMMUNICATIVE_OPERATORS
        .union(FlipBinaryExpressionIntention::CHANGE_SEMANTICS_OPERATORS)
        .union(FlipBinaryExpressionIntention::COMPARISON_OPERATORS);
    for op in operators.iter().filter_map(SyntaxKind::from_raw) {
        do_test(ctx, op.debug_name());
    }
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "FlipBinaryExpressionIntentionTest",
        "test all available operators",
        test_all_available_operators,
    );
}
