mod cargo_test_run_line_marker_contributor_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_test_run_line_marker_contributor_test::register(runner);
}
