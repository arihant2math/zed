mod crates_local_index_service_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    crates_local_index_service_test::register(runner);
}
