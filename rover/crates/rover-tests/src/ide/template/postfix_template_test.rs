//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/template/postfix/ElsePostfixTemplateTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/template/postfix/WhileNotPostfixTemplateTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

/// Boolean expressions and their negations.
const NEGATED_BIN_OPERATORS: [(&str, &str); 8] = [
    ("1 == 2", "1 != 2"),
    ("1 != 2", "1 == 2"),
    ("1 <= 2", "1 > 2"),
    ("1 >= 2", "1 < 2"),
    ("1 < 2", "1 >= 2"),
    ("1 > 2", "1 <= 2"),
    ("!(1 == 2)", "1 == 2"),
    ("(1 == 2)", "!(1 == 2)"),
];

fn check_negated_bin_operators(ctx: &MethodContext<'_>, template: &str, keyword: &str) {
    for (expr, negated) in NEGATED_BIN_OPERATORS {
        let before = format!(
            "
                fn main() {{
                    {expr}.{template}/*caret*/
                }}
            "
        );
        let after = format!(
            "
                fn main() {{
                    {keyword} {negated} {{/*caret*/}}
                }}
            "
        );
        ctx.call_str("doTest", &[&before, &after]);
    }
}

fn test_else_bin_operators_bool(ctx: &MethodContext<'_>) {
    check_negated_bin_operators(ctx, "else", "if");
}

fn test_while_not_bin_operators_bool(ctx: &MethodContext<'_>) {
    check_negated_bin_operators(ctx, "whilenot", "while");
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "ElsePostfixTemplateTest",
        "test bin operators bool",
        test_else_bin_operators_bool,
    );
    runner.register_ported(
        "WhileNotPostfixTemplateTest",
        "test bin operators bool",
        test_while_not_bin_operators_bool,
    );
}
