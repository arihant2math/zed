mod rs_formatter_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_formatter_test::register(runner);
}
