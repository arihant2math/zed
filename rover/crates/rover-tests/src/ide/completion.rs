mod rs_completion_auto_popup_test;
mod rs_completion_literal_suffix_auto_popup_test;
mod rs_completion_test;
mod rs_derive_completion_provider_test;
mod rs_literal_suffix_completion_provider_test;
mod rs_lookup_element_test;
mod rs_partial_parse_completion_test;
mod rs_repr_completion_provider_test;
mod rs_stdlib_completion_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_completion_auto_popup_test::register(runner);
    rs_completion_literal_suffix_auto_popup_test::register(runner);
    rs_completion_test::register(runner);
    rs_derive_completion_provider_test::register(runner);
    rs_lookup_element_test::register(runner);
    rs_literal_suffix_completion_provider_test::register(runner);
    rs_partial_parse_completion_test::register(runner);
    rs_repr_completion_provider_test::register(runner);
    rs_stdlib_completion_test::register(runner);
}
