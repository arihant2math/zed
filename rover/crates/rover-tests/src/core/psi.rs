mod rs_numeric_literal_value_test;
mod rs_rust_structure_modification_tracker_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_numeric_literal_value_test::register(runner);
    rs_rust_structure_modification_tracker_test::register(runner);
}
