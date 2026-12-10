mod docs_lowering_test;
mod macro_expansion_file_system_test;
mod rs_macro_call_under_cfg_test;
mod rs_macro_expansion_caching_test;
mod rs_macro_expansion_caching_toolchain_test;
mod rs_macro_expansion_error_test_base;
mod rs_macro_expansion_range_mapping_test;
mod rs_macro_expansion_test;
mod rs_proc_macro_expander_test;
mod rs_proc_macro_syntax_fixup_test;
mod rs_undo_after_typing_in_macro_test;
mod token_tree_json_test;
mod token_tree_parser_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    docs_lowering_test::register(runner);
    macro_expansion_file_system_test::register(runner);
    rs_macro_call_under_cfg_test::register(runner);
    rs_macro_expansion_caching_test::register(runner);
    rs_macro_expansion_caching_toolchain_test::register(runner);
    rs_macro_expansion_error_test_base::register(runner);
    rs_macro_expansion_range_mapping_test::register(runner);
    rs_macro_expansion_test::register(runner);
    rs_proc_macro_expander_test::register(runner);
    rs_proc_macro_syntax_fixup_test::register(runner);
    rs_undo_after_typing_in_macro_test::register(runner);
    token_tree_json_test::register(runner);
    token_tree_parser_test::register(runner);
}
