mod rs_psi_pattern_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_psi_pattern_test::register(runner);
}
