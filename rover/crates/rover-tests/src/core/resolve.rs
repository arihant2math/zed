mod rs_closures_resolve_test;
mod rs_literal_web_reference_provider_test;
mod rs_non_physical_file_resolve_test;
mod rs_operators_resolve;
mod rs_path_caching_root_test;
mod rs_resolve_cache_test;
mod rs_stdlib_resolve_test;
mod rs_type_aware_generic_resolve_test;
mod rs_type_aware_resolve_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_closures_resolve_test::register(runner);
    rs_literal_web_reference_provider_test::register(runner);
    rs_non_physical_file_resolve_test::register(runner);
    rs_operators_resolve::register(runner);
    rs_path_caching_root_test::register(runner);
    rs_resolve_cache_test::register(runner);
    rs_stdlib_resolve_test::register(runner);
    rs_type_aware_generic_resolve_test::register(runner);
    rs_type_aware_resolve_test::register(runner);
}
