mod rs_psi_structure_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_psi_structure_test::register(runner);
}
