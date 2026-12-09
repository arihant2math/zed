//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/surroundWith/RsSurroundWithTest.kt

use rover_test_harness::harness::check_by_text;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "RsSurroundWithTest",
        "test insert pair curly brace in use item",
        test_insert_pair_curly_brace_in_use_item,
    );
}

/// `withOptionValue(CodeInsightSettings::SURROUND_SELECTION_ON_QUOTE_TYPED, true)`: the option
/// is on by default.
fn test_insert_pair_curly_brace_in_use_item(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_text(
            fixture,
            "use std::<selection>mem</selection>;",
            "use std::{mem};",
            "main.rs",
            |fixture| {
                let hooks = fixture.hooks().clone();
                fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, "{")));
            },
        );
    });
}
