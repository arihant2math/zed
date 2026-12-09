mod cargo_command_line_test;
mod cargo_config_test;
mod cargo_project_generation_test;
mod cargo_test;
mod rustc_version_parsing_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_command_line_test::register(runner);
    cargo_config_test::register(runner);
    cargo_project_generation_test::register(runner);
    cargo_test::register(runner);
    rustc_version_parsing_test::register(runner);
}
