//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/type/RsArithmeticOpsTest.kt

use rover_core::psi::ext::{ArithmeticOp, OverloadableBinaryOperator};
use rover_test_harness::harness::RsTypificationTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// Checks the code of `template` with `$traitName`, `$itemName`, `$fnName` and `$sign`
/// substituted for every arithmetic operator.
fn test_expr_with_all_ops(ctx: &MethodContext<'_>, template: &str) {
    let base = RsTypificationTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    for op in ArithmeticOp::values() {
        let code = template
            .replace("$traitName", op.trait_name())
            .replace("$itemName", op.item_name())
            .replace("$fnName", op.fn_name())
            .replace("$sign", op.sign());
        base.test_expr(&code);
    }
}

fn test_same_type_of_lhs_and_rhs(ctx: &MethodContext<'_>) {
    test_expr_with_all_ops(
        ctx,
        r#"
        #[lang = "$itemName"]
        pub trait $traitName<RHS=Self> {
            type Output;
            fn $fnName(self, rhs: RHS) -> Self::Output;
        }

        struct Foo;

        impl $traitName for Foo {
            type Output = Foo;
            fn $fnName(self, rhs: Foo) -> Foo { unimplemented!() }
        }

        fn foo(lhs: Foo, rhs: Foo) {
            let x = lhs $sign rhs;
            x;
          //^ Foo
        }
        "#,
    );
}

fn test_same_type_of_lhs_and_rhs_with_self_output(ctx: &MethodContext<'_>) {
    test_expr_with_all_ops(
        ctx,
        r#"
        #[lang = "$itemName"]
        pub trait $traitName<RHS=Self> {
            type Output;
            fn $fnName(self, rhs: RHS) -> Self::Output;
        }

        struct Foo;

        impl $traitName for Foo {
            type Output = Self;
            fn $fnName(self, rhs: Self) -> Self { unimplemented!() }
        }

        fn foo(lhs: Foo, rhs: Foo) {
            let x = lhs $sign rhs;
            x;
          //^ Foo
        }
        "#,
    );
}

fn test_different_types_of_lhs_rhs_and_output(ctx: &MethodContext<'_>) {
    test_expr_with_all_ops(
        ctx,
        r#"
        #[lang = "$itemName"]
        pub trait $traitName<RHS=Self> {
            type Output;
            fn $fnName(self, rhs: RHS) -> Self::Output;
        }

        struct Foo;
        struct Bar;

        impl $traitName<i32> for Foo {
            type Output = Bar;
            fn $fnName(self, rhs: i32) -> Bar { unimplemented!() }
        }

        fn foo(lhs: Foo, rhs: i32) {
            let x = lhs $sign rhs;
            x;
          //^ Bar
        }
        "#,
    );
}

fn test_multiple_impls(ctx: &MethodContext<'_>) {
    test_expr_with_all_ops(
        ctx,
        r#"
        #[lang = "$itemName"]
        pub trait $traitName<RHS=Self> {
            type Output;
            fn $fnName(self, rhs: RHS) -> Self::Output;
        }

        struct Foo;
        struct Bar;
        struct FooBar;

        impl $traitName<f64> for Foo {
            type Output = Bar;
            fn $fnName(self, rhs: f64) -> Bar { unimplemented!() }
        }

        impl $traitName<i32> for Foo {
            type Output = FooBar;
            fn $fnName(self, rhs: i32) -> FooBar { unimplemented!() }
        }

        fn foo(lhs: Foo, rhs: i32) {
            let x = lhs $sign rhs;
            x;
          //^ FooBar
        }
        "#,
    );
}

fn test_with_rhs_reference_coercion(ctx: &MethodContext<'_>) {
    test_expr_with_all_ops(
        ctx,
        r#"
        #[lang = "deref"]
        trait Deref { type Target; }

        #[lang = "$itemName"]
        pub trait $traitName<RHS=Self> {
            type Output;
            fn $fnName(self, rhs: RHS) -> Self::Output;
        }

        struct Foo;
        struct Bar;

        struct X; struct Y;
        impl Deref for X { type Target = Y; }

        impl $traitName<&Y> for Foo {
            type Output = Bar;
            fn $fnName(self, rhs: &Y) -> Bar { unimplemented!() }
        }

        fn foo(lhs: Foo, rhs: X) {
            let x = lhs $sign &rhs;
            x;
          //^ Bar
        }
        "#,
    );
}

fn test_generic_lhs_and_output(ctx: &MethodContext<'_>) {
    test_expr_with_all_ops(
        ctx,
        r#"
        #[lang = "$itemName"]
        pub trait $traitName<RHS=Self> {
            type Output;
            fn $fnName(self, rhs: RHS) -> Self::Output;
        }

        struct Foo<T1>(T1);
        struct Bar;
        struct FooBar<T2>(T2);

        impl<T> $traitName<Bar> for Foo<T> {
            type Output = FooBar<T>;
            fn $fnName(self, rhs: Bar) -> FooBar<T> { unimplemented!() }
        }

        fn foo(lhs: Foo<i32>, rhs: Bar) {
            let x = lhs $sign rhs;
            x;
          //^ FooBar<i32>
        }
        "#,
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsArithmeticOpsTest",
        [
            test_same_type_of_lhs_and_rhs,
            test_same_type_of_lhs_and_rhs_with_self_output,
            test_different_types_of_lhs_rhs_and_output,
            test_multiple_impls,
            test_with_rhs_reference_coercion,
            test_generic_lhs_and_output
        ]
    );
}
