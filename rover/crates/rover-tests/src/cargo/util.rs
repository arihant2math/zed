mod cargo_args_parser_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_args_parser_test::register(runner);
}
