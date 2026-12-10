//! Hand ports of the borrow checker tests whose expectations follow the MIR borrow checker,
//! which is enabled by default.

mod rs_borrow_checker_borrows_test;
mod rs_borrow_checker_fixes_test;
mod rs_borrow_checker_moves_test;

use rover_test_harness::harness::{HighlightFlags, RsAnnotationTestBase};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

pub fn register(runner: &mut CorpusRunner) {
    rs_borrow_checker_borrows_test::register(runner);
    rs_borrow_checker_fixes_test::register(runner);
    rs_borrow_checker_moves_test::register(runner);
}

/// `RsInspectionsTestBase(RsBorrowCheckerInspection::class)` configured like the test method.
fn borrow_checker(ctx: &MethodContext<'_>) -> RsAnnotationTestBase {
    RsAnnotationTestBase::with_inspection("RsBorrowCheckerInspection")
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
}

/// `checkWarn = false`.
const WITHOUT_WARNINGS: HighlightFlags = HighlightFlags {
    check_warn: false,
    check_info: false,
    check_weak_warn: false,
    ignore_extra_highlighting: false,
};
