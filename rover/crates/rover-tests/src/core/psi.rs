mod rs_numeric_literal_value_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_numeric_literal_value_test::register(runner);
}
