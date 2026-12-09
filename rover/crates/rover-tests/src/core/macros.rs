mod rs_macro_expansion_test;
mod token_tree_parser_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_macro_expansion_test::register(runner);
    token_tree_parser_test::register(runner);
}
