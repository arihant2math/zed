mod rs_project_name_validation_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_project_name_validation_test::register(runner);
}
