mod cargo_command_line_test;
mod cargo_test;
mod rustc_version_parsing_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_command_line_test::register(runner);
    cargo_test::register(runner);
    rustc_version_parsing_test::register(runner);
}
