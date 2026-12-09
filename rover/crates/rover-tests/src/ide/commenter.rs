mod rs_commenter_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_commenter_test::register(runner);
}
