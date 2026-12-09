mod rustfmt_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rustfmt_test::register(runner);
}
