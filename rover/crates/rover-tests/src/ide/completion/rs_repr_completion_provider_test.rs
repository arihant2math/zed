//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsReprCompletionProviderTest.kt

use rover_core::types::ty::TyInteger;
use rover_test_harness::json_runner::{Arg, CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_complete_on_enum(ctx: &MethodContext<'_>) {
    let variants = ["C", "transparent", "align()"]
        .into_iter()
        .chain(TyInteger::NAMES);
    ctx.call(
        "checkContainsCompletion",
        vec![
            Arg::strings(variants),
            Arg::string(
                "
        #[repr(/*caret*/)]
        enum E { A }
    ",
            ),
        ],
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsReprCompletionProviderTest",
        [test_complete_on_enum]
    );
}
