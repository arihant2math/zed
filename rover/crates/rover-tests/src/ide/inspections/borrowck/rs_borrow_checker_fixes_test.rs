//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/inspections/borrowck/RsBorrowCheckerFixesTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use super::{WITHOUT_WARNINGS, borrow_checker};

const FIX: &str = "Derive Copy trait";

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsBorrowCheckerFixesTest",
        [
            test_derive_copy_on_struct,
            test_derive_copy_on_struct_with_attr,
            test_derive_copy_on_enum,
            test_derive_copy_is_unavailable_on_non_copyable_enum,
            test_derive_copy_is_unavailable_on_non_copyable_struct,
            test_derive_copy_on_struct_with_impl_clone,
        ]
    );
}

fn test_derive_copy_on_struct(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_fix_by_text_with(
        FIX,
        r#"
        struct S;

        fn main() {
            let x = S;
            let y = x;
            <error descr="Use of moved value [E0382]">x<caret></error>;
        }
    "#,
        r#"
        #[derive(Clone, Copy)]
        struct S;

        fn main() {
            let x = S;
            let y = x;
            x;
        }
    "#,
        WITHOUT_WARNINGS,
    );
}

fn test_derive_copy_on_struct_with_attr(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_fix_by_text_with(
        FIX,
        r#"
        #[derive(PartialOrd, /* come comment */ PartialEq)]
        struct S;

        fn main() {
            let x = S;
            let y = x;
            <error descr="Use of moved value [E0382]">x<caret></error>;
        }
    "#,
        r#"
        #[derive(PartialOrd, /* come comment */ PartialEq, Clone, Copy)]
        struct S;

        fn main() {
            let x = S;
            let y = x;
            x;
        }
    "#,
        WITHOUT_WARNINGS,
    );
}

fn test_derive_copy_on_enum(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_fix_by_text_with(
        FIX,
        r#"
        enum E { One }

        fn main() {
            let x = E::One;
            let y = x;
            <error descr="Use of moved value [E0382]">x<caret></error>;
        }
    "#,
        r#"
        #[derive(Clone, Copy)]
        enum E { One }

        fn main() {
            let x = E::One;
            let y = x;
            x;
        }
    "#,
        WITHOUT_WARNINGS,
    );
}

fn test_derive_copy_is_unavailable_on_non_copyable_enum(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_fix_is_unavailable_with(
        FIX,
        r#"
        struct S;
        enum E { One, Two(S) }

        fn main() {
            let x = E::One;
            let y = x;
            <error descr="Use of moved value [E0382]">x<caret></error>;
        }
    "#,
        WITHOUT_WARNINGS,
    );
}

fn test_derive_copy_is_unavailable_on_non_copyable_struct(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_fix_is_unavailable_with(
        FIX,
        r#"
        struct T;
        struct S { data: T }

        fn main() {
            let x = S { data: T };
            x.data;
            <error descr="Use of moved value [E0382]">x.data</error><caret>;
        }
    "#,
        WITHOUT_WARNINGS,
    );
}

fn test_derive_copy_on_struct_with_impl_clone(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_fix_by_text_with(
        FIX,
        r#"
        struct S;
        impl Clone for S { fn clone(&self) -> S { unimplemented!() } }

        fn main() {
            let x = S;
            let y = x;
            <error descr="Use of moved value [E0382]">x<caret></error>;
        }
    "#,
        r#"
        #[derive(Copy)]
        struct S;
        impl Clone for S { fn clone(&self) -> S { unimplemented!() } }

        fn main() {
            let x = S;
            let y = x;
            x;
        }
    "#,
        WITHOUT_WARNINGS,
    );
}
