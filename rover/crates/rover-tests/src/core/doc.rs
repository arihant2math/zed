mod rs_doc_remove_decoration_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_doc_remove_decoration_test::register(runner);
}
