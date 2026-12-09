mod rs_quick_documentation_test;
mod rs_rendered_documentation_test;
mod rs_stdlib_resolve_link_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_quick_documentation_test::register(runner);
    rs_rendered_documentation_test::register(runner);
    rs_stdlib_resolve_link_test::register(runner);
}
