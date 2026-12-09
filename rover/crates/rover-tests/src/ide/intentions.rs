mod extract_inline_module_intention_test;
mod flip_binary_expression_intention_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    extract_inline_module_intention_test::register(runner);
    flip_binary_expression_intention_test::register(runner);
}
