//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/type/RsExpressionTypeInferenceTest.kt

use rover_test_harness::json_runner::{Arg, CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_bin_operators_bool(ctx: &MethodContext<'_>) {
    let cases = [
        ("1 == 2", "bool"),
        ("1 != 2", "bool"),
        ("1 <= 2", "bool"),
        ("1 >= 2", "bool"),
        ("1 < 2", "bool"),
        ("1 > 2", "bool"),
        ("true && false", "bool"),
        ("true || false", "bool"),
    ];
    for (i, (expr, ty)) in cases.into_iter().enumerate() {
        let code = format!(
            "
                fn main() {{
                    let x = {expr};
                    x;
                  //^ {ty}
                }}
                "
        );
        ctx.call(
            "testExpr",
            vec![Arg::string(code), Arg::string(format!("Case number: {i}"))],
        );
    }
}

fn test_assign(ctx: &MethodContext<'_>) {
    for op in [
        "=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
    ] {
        let code = format!(
            "
            fn main() {{
                let mut x;
                let y = (x {op} 2);
                y
              //^ ()
            }}
        "
        );
        ctx.call_str("testExpr", &[&code]);
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsExpressionTypeInferenceTest",
        [test_bin_operators_bool, test_assign]
    );
}
