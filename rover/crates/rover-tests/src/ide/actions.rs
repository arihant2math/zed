mod rs_create_crate_action_test;
mod rs_move_left_right_handler_test;
mod share_in_playground_action_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_create_crate_action_test::register(runner);
    rs_move_left_right_handler_test::register(runner);
    share_in_playground_action_test::register(runner);
}
