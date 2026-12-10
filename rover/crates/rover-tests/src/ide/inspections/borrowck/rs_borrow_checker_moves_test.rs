//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/inspections/borrowck/RsBorrowCheckerMovesTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use super::{WITHOUT_WARNINGS, borrow_checker};

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsBorrowCheckerMovesTest",
        [
            test_no_move_error_e0382_when_let_in_while,
            test_no_move_error_e0382_after_noreturn,
        ]
    );
}

/// `xs` is declared without being initialized, which the MIR borrow checker reports.
fn test_no_move_error_e0382_when_let_in_while(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_by_text_with(
        r#"
        struct S { a: i32 }

        fn main() {
            let mut xs: Vec<S>;
            while let Some(x) = <error descr="Use of possibly uninitialized variable [E0381]">xs.pop()</error> {
                f(x);
            }
        }

        fn f(node: S) {}
    "#,
        WITHOUT_WARNINGS,
    );
}

/// Issue [#3251](https://github.com/intellij-rust/intellij-rust/issues/3251): calls of
/// functions returning `!` don't return.
fn test_no_move_error_e0382_after_noreturn(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_by_text_with(
        r#"
        fn noreturn() -> ! { panic!() }

        struct S;
        fn consume(s: S) {}

        fn main() {
            let s = S;
            if true {
                consume(s);
                noreturn();
            }
            consume(s);
        }
    "#,
        WITHOUT_WARNINGS,
    );
}
