mod rs_find_usages_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_find_usages_test::register(runner);
}
