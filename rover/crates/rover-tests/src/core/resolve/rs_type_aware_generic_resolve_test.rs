//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsTypeAwareGenericResolveTest.kt

use rover_core::psi::ext::{ArithmeticOp, OverloadableBinaryOperator};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// `checkByCode` of `template` for every arithmetic operator.
fn check_with_arithmetic_ops(ctx: &MethodContext<'_>, template: &str) {
    for op in ArithmeticOp::values() {
        let code = template
            .replace("$traitName", op.trait_name())
            .replace("$itemName", op.item_name())
            .replace("$fnName", op.fn_name())
            .replace("$sign", op.sign());
        ctx.call_str("checkByCode", &[&code]);
    }
}

fn test_arithmetic_operations(ctx: &MethodContext<'_>) {
    check_with_arithmetic_ops(
        ctx,
        r#"
        #[lang = "$itemName"]
        pub trait $traitName<RHS=Self> {
            type Output;
            fn $fnName(self, rhs: RHS) -> Self::Output;
        }

        struct Foo;
        struct Bar;

        impl Bar {
            fn bar(&self) { unimplemented!() }
              //X
        }

        impl $traitName<i32> for Foo {
            type Output = Bar;
            fn $fnName(self, rhs: i32) -> Bar { unimplemented!() }
        }

        fn foo(lhs: Foo, rhs: i32) {
            let x = lhs $sign rhs;
            x.bar()
             //^
        }
        "#,
    );
}

fn test_arithmetic_operations_with_multiple_impls(ctx: &MethodContext<'_>) {
    check_with_arithmetic_ops(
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

        impl Bar {
            fn foo(&self) { unimplemented!() }
        }

        impl FooBar {
            fn foo(&self) { unimplemented!() }
              //X
        }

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
            x.foo()
             //^
        }
        "#,
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsTypeAwareGenericResolveTest",
        [
            test_arithmetic_operations,
            test_arithmetic_operations_with_multiple_impls
        ]
    );
}
