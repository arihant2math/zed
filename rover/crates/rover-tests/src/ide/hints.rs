mod rs_inlay_parameter_hints_provider_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_inlay_parameter_hints_provider_test::register(runner);
}
