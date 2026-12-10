mod rs_build_action_test;
mod rs_create_crate_action_test;
mod rs_move_left_right_handler_test;
mod rs_show_macro_expansion_actions_test;
pub(crate) mod share_in_playground_action_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_build_action_test::register(runner);
    rs_create_crate_action_test::register(runner);
    rs_move_left_right_handler_test::register(runner);
    rs_show_macro_expansion_actions_test::register(runner);
    share_in_playground_action_test::register(runner);
}
