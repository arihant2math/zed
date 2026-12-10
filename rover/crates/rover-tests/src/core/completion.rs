mod rs_completion_tab_out_test;
mod rs_keyword_completion_contributor_test;
mod rs_macro_bracket_completion_test;
mod rs_out_of_scope_items_completion_test;
mod rs_partial_macro_argument_completion_test;
mod rs_psi_pattern_test;
mod rs_resolve_cache_completion_test;
mod rs_trait_method_completion_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_completion_tab_out_test::register(runner);
    rs_keyword_completion_contributor_test::register(runner);
    rs_macro_bracket_completion_test::register(runner);
    rs_out_of_scope_items_completion_test::register(runner);
    rs_partial_macro_argument_completion_test::register(runner);
    rs_psi_pattern_test::register(runner);
    rs_resolve_cache_completion_test::register(runner);
    rs_trait_method_completion_test::register(runner);
}
