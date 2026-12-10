mod rs_escapes_lexer_test_case;
mod rs_restart_lexing_test_case;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_escapes_lexer_test_case::register(runner);
    rs_restart_lexing_test_case::register(runner);
}
