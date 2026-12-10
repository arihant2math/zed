mod add_async_recursion_attribute_fix_test;
mod add_struct_fields_fix_test;
mod add_turbofish_fix_test;
mod add_unsafe_fix_test;
mod apply_suggestion_fix_test;
mod convert_to_sized_type_fix_test;
mod fix_vis_restriction_test;
mod rs_async_non_move_closure_with_parameters_test;
mod rs_doctest_annotator_test;
mod rs_highlighting_annotator_test;
mod rs_macro_expansion_highlighting_pass_test;
mod rs_syntax_errors_annotator_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    add_async_recursion_attribute_fix_test::register(runner);
    add_struct_fields_fix_test::register(runner);
    add_turbofish_fix_test::register(runner);
    add_unsafe_fix_test::register(runner);
    apply_suggestion_fix_test::register(runner);
    convert_to_sized_type_fix_test::register(runner);
    fix_vis_restriction_test::register(runner);
    rs_async_non_move_closure_with_parameters_test::register(runner);
    rs_doctest_annotator_test::register(runner);
    rs_highlighting_annotator_test::register(runner);
    rs_macro_expansion_highlighting_pass_test::register(runner);
    rs_syntax_errors_annotator_test::register(runner);
}
