//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/navigation/goto/RsGotoImplementationsTest.kt

use rover_test_harness::harness::check_editor_action;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::markers::has_caret_marker;

/// `doSingleTargetTest(before, after)`: `checkEditorAction` of `GotoImplementation`.
fn do_single_target_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let before = ctx.call.string(0)?;
    let after = ctx.call.string(1)?;
    check_editor_action(&ctx.base(), before, after, "GotoImplementation", true);
    Ok(())
}

/// `doMultipleTargetsTest(before, vararg expected)`: the presentations of the targets of
/// `CodeInsightTestUtil.gotoImplementation` at the caret of `before` are `expected`.
fn do_multiple_targets_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let before = ctx.call.string(0)?;
    let expected = ctx.call.positional()[1..]
        .iter()
        .map(|arg| arg.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| Unsupported::new("`doMultipleTargetsTest` needs string expectations"))?;
    ctx.base().run(|fixture| {
        assert!(
            has_caret_marker(before),
            "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
        );
        fixture.inline_main(before);
        let hooks = fixture.hooks().clone();
        let actual = fixture
            .with_editor(|db, editor| expect_hook(hooks.goto_implementation_targets(db, editor)));
        assert_eq!(expected, actual);
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsGotoImplementationsTest",
        "doSingleTargetTest",
        do_single_target_test,
    );
    runner.register(
        "RsGotoImplementationsTest",
        "doMultipleTargetsTest",
        do_multiple_targets_test,
    );
}
