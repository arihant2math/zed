mod rs_brace_matcher_test;
mod rs_quote_handler_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_brace_matcher_test::register(runner);
    rs_quote_handler_test::register(runner);
}
