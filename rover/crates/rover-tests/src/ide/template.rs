mod postfix_template_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    postfix_template_test::register(runner);
}
