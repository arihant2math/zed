//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsStdlibResolveTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_resolve_in_os_module_unix(ctx: &MethodContext<'_>) {
    if !cfg!(unix) {
        return;
    }
    ctx.call_str(
        "stubOnlyResolve",
        &[r#"
            //- main.rs
            use std::os::unix;
                        //^ ...std/src/os/unix/mod.rs
        "#],
    );
}

fn test_resolve_in_os_module_windows(ctx: &MethodContext<'_>) {
    if !cfg!(windows) {
        return;
    }
    ctx.call_str(
        "stubOnlyResolve",
        &[r#"
            //- main.rs
            use std::os::windows;
                        //^ ...std/src/os/windows/mod.rs
        "#],
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsStdlibResolveTest",
        [
            test_resolve_in_os_module_unix,
            test_resolve_in_os_module_windows
        ]
    );
}
