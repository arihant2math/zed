//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsPartialParseCompletionTest.kt

use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_test_harness::util::trim_indent;

fn test_statement_recovery(ctx: &MethodContext<'_>) {
    let before = "
        fn ubik() { }

        fn main() {
            let _ =

            let _ = ubi/*caret*/
        }
    ";
    let after = "
        fn ubik() { }

        fn main() {
            let _ =

            let _ = ubik()
        }
    ";
    ctx.run(|fixture| {
        fixture.inline_file(&trim_indent(before), "main.rs");
        RsCompletionTestBase::execute_solo_completion(fixture);
        fixture.unwrap_test_wrapping();
        fixture.check_result(&trim_indent(after));
    });
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsPartialParseCompletionTest",
        [test_statement_recovery]
    );
}
