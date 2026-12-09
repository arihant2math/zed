mod highlight_filter_test_base;
mod rs_backtrace_filter_cargo_test;
mod rs_backtrace_filter_test;
mod rs_console_filter_test;
mod rs_dbg_filter_test;
mod rs_explain_filter_test;
mod rs_panic_filter_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_backtrace_filter_cargo_test::register(runner);
    rs_backtrace_filter_test::register(runner);
    rs_console_filter_test::register(runner);
    rs_dbg_filter_test::register(runner);
    rs_explain_filter_test::register(runner);
    rs_panic_filter_test::register(runner);
}
