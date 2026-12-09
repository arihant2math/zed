mod snapshot_list_test;
mod snapshot_map_test;
mod snapshot_set_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    snapshot_list_test::register(runner);
    snapshot_map_test::register(runner);
    snapshot_set_test::register(runner);
}
