//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/inspections/borrowck/RsBorrowCheckerBorrowsTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use super::{WITHOUT_WARNINGS, borrow_checker};

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "RsBorrowCheckerBorrowsTest", [test_e0505_2]);
}

/// A borrow is in scope only while the reference may still be used, so the move is an error
/// only when `b` is used after it.
fn test_e0505_2(ctx: &MethodContext<'_>) {
    borrow_checker(ctx).check_by_text_with(
        r#"
        struct S;
        fn main() {
            let a = S;
            let b = &a;
            let c = <error descr="A value was moved out while it was still borrowed [E0505]">a</error>;
            b;
        }
    "#,
        WITHOUT_WARNINGS,
    );
    borrow_checker(ctx).check_by_text_with(
        r#"
        struct S;
        fn main() {
            let a = S;
            let b = &a;
            let c = a;
        }
    "#,
        WITHOUT_WARNINGS,
    );
}
