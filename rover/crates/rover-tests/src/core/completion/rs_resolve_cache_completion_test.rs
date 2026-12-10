//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsResolveCacheCompletionTest.kt

use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported, completion_base};
use rover_test_harness::markers::{has_caret_marker, replace_caret_marker};

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsResolveCacheCompletionTest", "doTest", do_test);
}

/// `doTest(before, after, vararg toType)`: types each string, commits the document so the
/// resolve caches see the modification, and completes the single variant after each one.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (before, after) = (call.string(0)?, call.string(1)?);
    let to_type = (2..call.positional().len())
        .map(|index| call.string(index))
        .collect::<Result<Vec<_>, _>>()?;
    completion_base(ctx).run(|fixture| {
        fixture.inline_main(before);
        assert!(
            has_caret_marker(before),
            "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
        );
        for text in &to_type {
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, text)));
            fixture.commit_editor();
            RsCompletionTestBase::execute_solo_completion(fixture);
        }
        fixture.check_result(&replace_caret_marker(after));
    });
    Ok(())
}
