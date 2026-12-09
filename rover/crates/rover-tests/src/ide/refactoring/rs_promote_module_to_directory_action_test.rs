//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RsPromoteModuleToDirectoryActionTest.kt

use rover_ide::refactoring::RsPromoteModuleToDirectoryAction;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use super::{FileAction, check_file_action};

const ACTION: FileAction = FileAction {
    is_enabled: |db, elements| {
        RsPromoteModuleToDirectoryAction.is_enabled_on_elements(db, elements)
    },
    invoke: |ctx, elements| RsPromoteModuleToDirectoryAction.invoke_on_elements(ctx, elements),
};

fn check(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    check_file_action(ctx, &ACTION)
}

pub fn register(runner: &mut CorpusRunner) {
    for callee in ["checkAvailable", "checkNotAvailable"] {
        runner.register_non_literal("RsPromoteModuleToDirectoryActionTest", callee, check);
    }
}
