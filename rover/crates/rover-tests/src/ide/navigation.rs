mod goto;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    goto::register(runner);
}
