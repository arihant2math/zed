mod rs_cfg_not_test_index_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_cfg_not_test_index_test::register(runner);
}
