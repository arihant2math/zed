//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/type/RsStdlibExpressionTypeInferenceTest.kt

use rover_core::psi::ext::{
    ArithmeticAssignmentOp, ArithmeticOp, ComparisonOp, EqualityOp, OverloadableBinaryOperator,
};
use rover_core::types::ty::{TyFloat, TyInteger};
use rover_test_harness::json_runner::{Arg, CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn do_test_bin_op(
    ctx: &MethodContext<'_>,
    lhs_type: &str,
    op: &dyn OverloadableBinaryOperator,
    rhs_literal: &str,
    expected_output_type: &str,
) {
    let sign = op.sign();
    let is_shift = matches!(sign, "<<" | ">>" | "<<=" | ">>=");
    let expected_rhs_type = if is_shift { "i32" } else { lhs_type };
    let code = format!(
        "
            //- main.rs
            fn foo(lhs: {lhs_type}) {{
                let rhs = {rhs_literal};
                let x = lhs {sign} rhs;
                (x, rhs);
              //^ ({expected_output_type}, {expected_rhs_type})
            }}
        "
    );
    ctx.call_str("stubOnlyTypeInfer", &[&code]);
}

fn test_all_arithmetic_ops_with_all_numeric_types(ctx: &MethodContext<'_>) {
    for numeric in TyInteger::NAMES {
        for op in ArithmeticOp::values() {
            do_test_bin_op(ctx, numeric, op, "0", numeric);
        }
    }
    let float_ops = [
        ArithmeticOp::Add,
        ArithmeticOp::Sub,
        ArithmeticOp::Mul,
        ArithmeticOp::Div,
    ];
    for numeric in TyFloat::NAMES {
        for op in &float_ops {
            do_test_bin_op(ctx, numeric, op, "0.0", numeric);
        }
    }
}

fn test_all_arithmetic_assignment_ops_with_all_numeric_types(ctx: &MethodContext<'_>) {
    for numeric in TyInteger::NAMES {
        for op in ArithmeticAssignmentOp::values() {
            do_test_bin_op(ctx, numeric, op, "0", "()");
        }
    }
    let float_ops = [
        ArithmeticAssignmentOp::Pluseq,
        ArithmeticAssignmentOp::Minuseq,
        ArithmeticAssignmentOp::Muleq,
        ArithmeticAssignmentOp::Diveq,
    ];
    for numeric in TyFloat::NAMES {
        for op in &float_ops {
            do_test_bin_op(ctx, numeric, op, "0.0", "()");
        }
    }
}

fn test_all_cmp_ops_with_all_numeric_types(ctx: &MethodContext<'_>) {
    let ops: Vec<&dyn OverloadableBinaryOperator> = EqualityOp::values()
        .iter()
        .map(|it| it as &dyn OverloadableBinaryOperator)
        .chain(
            ComparisonOp::values()
                .iter()
                .map(|it| it as &dyn OverloadableBinaryOperator),
        )
        .collect();
    for numeric in TyInteger::NAMES {
        for &op in &ops {
            do_test_bin_op(ctx, numeric, op, "0", "bool");
        }
    }
    for numeric in TyFloat::NAMES {
        for &op in &ops {
            do_test_bin_op(ctx, numeric, op, "0.0", "bool");
        }
    }
}

fn test_custom_macros_with_stdlib_names(ctx: &MethodContext<'_>) {
    let macros = [
        ("dbg", 1),
        ("format", 1),
        ("format_args", 1),
        ("format_args_nl", 1),
        ("write", 1),
        ("writeln", 1),
        ("print", 1),
        ("println", 1),
        ("eprint", 1),
        ("eprintln", 1),
        ("panic", 1),
        ("unimplemented", 1),
        ("unreachable", 1),
        ("todo", 1),
        ("assert", 1),
        ("debug_assert", 1),
        ("assert_eq", 2),
        ("assert_ne", 2),
        ("debug_assert_eq", 2),
        ("debug_assert_ne", 2),
        ("vec", 1),
        ("include_str", 1),
        ("include_bytes", 1),
        ("concat", 1),
        ("env", 1),
        ("option_env", 1),
        ("line", 0),
        ("column", 0),
        ("file", 0),
        ("stringify", 1),
        ("cfg", 1),
        ("module_path", 0),
    ];
    for (name, args_count) in macros {
        let args_definition = (0..=args_count)
            .map(|it| format!("$ x{it}:expr"))
            .collect::<Vec<_>>()
            .join(", ");
        let args = vec!["\"it\""; args_count + 1].join(", ");
        let code = format!(
            "
            //- main.rs
                struct S;
                macro_rules! {name} {{
                    ({args_definition}) => {{ S }};
                }}

                fn main() {{
                    let a = {name}!({args});
                    a;
                  //^ S
                }}
            "
        );
        ctx.call(
            "stubOnlyTypeInfer",
            vec![
                Arg::string(code),
                Arg::named("description", Arg::string(format!("Macro `{name}`"))),
            ],
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsStdlibExpressionTypeInferenceTest",
        [
            test_all_arithmetic_ops_with_all_numeric_types,
            test_all_arithmetic_assignment_ops_with_all_numeric_types,
            test_all_cmp_ops_with_all_numeric_types,
            test_custom_macros_with_stdlib_names
        ]
    );
}
