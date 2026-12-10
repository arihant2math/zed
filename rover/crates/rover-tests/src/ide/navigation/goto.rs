mod rs_goto_declaration_test;
mod rs_goto_implementations_test;
mod rs_goto_super_handler_test;
mod rs_goto_type_declaration_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_goto_declaration_test::register(runner);
    rs_goto_implementations_test::register(runner);
    rs_goto_super_handler_test::register(runner);
    rs_goto_type_declaration_test::register(runner);
}
