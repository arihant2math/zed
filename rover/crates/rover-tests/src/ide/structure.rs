mod rs_breadcrumbs_info_provider_test;
mod rs_nav_bar_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_breadcrumbs_info_provider_test::register(runner);
    rs_nav_bar_test::register(runner);
}
