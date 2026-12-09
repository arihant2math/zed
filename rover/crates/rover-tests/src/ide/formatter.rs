mod rs_formatter_test;
mod rs_trailing_comma_format_processor_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_formatter_test::register(runner);
    rs_trailing_comma_format_processor_test::register(runner);
}
