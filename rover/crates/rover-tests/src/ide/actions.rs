mod rs_move_left_right_handler_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_move_left_right_handler_test::register(runner);
}
