//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsStdlibCompletionTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_complete_items_from_os_module_unix(ctx: &MethodContext<'_>) {
    if !cfg!(unix) {
        return;
    }
    ctx.call_str(
        "doSingleCompletion",
        &[
            "
            use std::os::uni/*caret*/
        ",
            "
            use std::os::unix/*caret*/
        ",
        ],
    );
}

fn test_complete_items_from_os_module_windows(ctx: &MethodContext<'_>) {
    if !cfg!(windows) {
        return;
    }
    ctx.call_str(
        "doSingleCompletion",
        &[
            "
            use std::os::win/*caret*/
        ",
            "
            use std::os::windows/*caret*/
        ",
        ],
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsStdlibCompletionTest",
        [
            test_complete_items_from_os_module_unix,
            test_complete_items_from_os_module_windows
        ]
    );
}
