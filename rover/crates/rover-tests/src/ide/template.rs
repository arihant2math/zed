mod postfix_template_test;
mod rs_editable_postfix_template_test;
mod rs_live_templates_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    postfix_template_test::register(runner);
    rs_editable_postfix_template_test::register(runner);
    rs_live_templates_test::register(runner);
}
