mod rs_breadcrumbs_info_provider_test;
mod rs_nav_bar_test;
mod rs_structure_view_model_test;
mod rs_structure_view_test_base;
mod rs_structure_view_toggleable_action_test;
mod rs_visibility_sorter_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_breadcrumbs_info_provider_test::register(runner);
    rs_nav_bar_test::register(runner);
    rs_structure_view_model_test::register(runner);
    rs_structure_view_toggleable_action_test::register(runner);
    rs_visibility_sorter_test::register(runner);
}
