mod cargo_test_run_state_patch_args_test;
mod producers;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_test_run_state_patch_args_test::register(runner);
    producers::register(runner);
}
