//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsOperatorsResolve.kt

use rover_core::psi::ext::{
    ArithmeticAssignmentOp, ArithmeticOp, ComparisonOp, EqualityOp, OverloadableBinaryOperator,
};
use rover_test_harness::harness::RsResolveTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// Checks the code of `template` with `$traitName`, `$itemName`, `$fnName` and `$sign`
/// substituted for every operator of `operators`.
fn test_with_all_ops(
    ctx: &MethodContext<'_>,
    operators: &[impl OverloadableBinaryOperator],
    template: &str,
) {
    let base = RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    for op in operators {
        let code = template
            .replace("$traitName", op.trait_name())
            .replace("$itemName", op.item_name())
            .replace("$fnName", op.fn_name())
            .replace("$sign", op.sign());
        base.check_by_code(&code);
    }
}

fn test_arithmetic_binary_operators(ctx: &MethodContext<'_>) {
    test_with_all_ops(
        ctx,
        ArithmeticOp::values(),
        r#"
        #[lang = "$itemName"]
        pub trait $traitName<RHS=Self> {
            type Output;
            fn $fnName(self, rhs: RHS) -> Self::Output;
        }

        struct Foo;
        struct Bar;

        impl $traitName<Bar> for Foo {
            type Output = Foo;
            fn $fnName(self, rhs: Bar) -> Foo { unimplemented!() }
             //X
        }

        fn foo(lhs: Foo, rhs: Bar) {
            let x = lhs $sign rhs;
                      //^
        }
        "#,
    );
}

fn test_equality_binary_operators(ctx: &MethodContext<'_>) {
    test_with_all_ops(
        ctx,
        EqualityOp::values(),
        r#"
        #[lang = "eq"]
        pub trait PartialEq<Rhs: ?Sized = Self> {
            fn eq(&self, other: &Rhs) -> bool;
            fn ne(&self, other: &Rhs) -> bool { !self.eq(other) }
        }

        struct Foo;
        struct Bar;

        impl PartialEq<Bar> for Foo {
            fn eq(&self, rhs: &Bar) -> bool { unimplemented!() }
             //X
        }

        fn foo(lhs: Foo, rhs: Bar) {
            let x = lhs $sign rhs;
                      //^
        }
        "#,
    );
}

fn test_comparison_binary_operators(ctx: &MethodContext<'_>) {
    test_with_all_ops(
        ctx,
        ComparisonOp::values(),
        r#"
        #[lang = "partial_ord"]
        pub trait PartialOrd<Rhs: ?Sized = Self>: PartialEq<Rhs> {
            fn partial_cmp(&self, other: &Rhs) -> Option<Ordering>;
        }

        struct Foo;
        struct Bar;

        impl PartialOrd<Bar> for Foo {
            fn partial_cmp(&self, other: &Bar) -> Option<Ordering> { unimplemented!() }
              //X
        }

        fn foo(lhs: Foo, rhs: Bar) {
            let x = lhs $sign rhs;
                      //^
        }
        "#,
    );
}

fn test_assignment_binary_operators(ctx: &MethodContext<'_>) {
    test_with_all_ops(
        ctx,
        ArithmeticAssignmentOp::values(),
        r#"
        #[lang = "$itemName"]
        pub trait $traitName<Rhs=Self> {
            fn $fnName(&mut self, rhs: Rhs);
        }

        struct Foo;
        struct Bar;

        impl $traitName<Bar> for Foo {
            fn $fnName(&mut self, rhs: Bar) { unimplemented!() }
             //X
        }

        fn foo(lhs: Foo, rhs: Bar) {
            lhs $sign rhs;
              //^
        }
        "#,
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsOperatorsResolve",
        [
            test_arithmetic_binary_operators,
            test_equality_binary_operators,
            test_comparison_binary_operators,
            test_assignment_binary_operators
        ]
    );
}
