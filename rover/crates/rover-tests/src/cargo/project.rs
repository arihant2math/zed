mod model;

pub(crate) use model::CUSTOM_TARGET_JSON;
mod rs_project_settings_service_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    model::register(runner);
    rs_project_settings_service_test::register(runner);
}
