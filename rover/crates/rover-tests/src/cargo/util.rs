mod cargo_args_parser_test;
mod cargo_command_completion_provider_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_args_parser_test::register(runner);
    cargo_command_completion_provider_test::register(runner);
}
