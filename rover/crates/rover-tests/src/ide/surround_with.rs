mod rs_surround_with_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_surround_with_test::register(runner);
}
