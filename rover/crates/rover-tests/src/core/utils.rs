mod rs_demangler_test;
mod rs_escapes_utils_test;
mod rs_graph_test;
mod snapshot;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_demangler_test::register(runner);
    rs_escapes_utils_test::register(runner);
    rs_graph_test::register(runner);
    snapshot::register(runner);
}
