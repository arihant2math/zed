mod rs_ansi_escape_decoder_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_ansi_escape_decoder_test::register(runner);
}
