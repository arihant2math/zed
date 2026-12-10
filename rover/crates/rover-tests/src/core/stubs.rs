mod index;
mod rs_block_stub_test;
mod rs_lazy_block_stub_creation_test;
pub(crate) mod rs_lazy_block_stub_creation_test_base;
mod rs_stub_access_test;
mod rs_stub_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    index::register(runner);
    rs_block_stub_test::register(runner);
    rs_lazy_block_stub_creation_test::register(runner);
    rs_stub_access_test::register(runner);
    rs_stub_test::register(runner);
}
