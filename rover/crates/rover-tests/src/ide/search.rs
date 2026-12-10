mod rs_find_usages_test;
mod rs_read_write_access_detector_test;
mod rs_usage_view_tree_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_find_usages_test::register(runner);
    rs_read_write_access_detector_test::register(runner);
    rs_usage_view_tree_test::register(runner);
}
