mod rs_arithmetic_ops_test;
mod rs_expression_type_inference_test;
mod rs_implicit_traits_test;
mod rs_primitive_type_impls_test;
mod rs_scope_test;
mod rs_stdlib_expression_type_inference_test;
mod rs_type_inference_caching_test;
mod rs_unification_table_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_arithmetic_ops_test::register(runner);
    rs_expression_type_inference_test::register(runner);
    rs_implicit_traits_test::register(runner);
    rs_primitive_type_impls_test::register(runner);
    rs_scope_test::register(runner);
    rs_stdlib_expression_type_inference_test::register(runner);
    rs_type_inference_caching_test::register(runner);
    rs_unification_table_test::register(runner);
}
