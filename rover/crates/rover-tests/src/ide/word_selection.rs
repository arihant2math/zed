mod rs_selection_handler_test_base;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_selection_handler_test_base::register(runner);
}
