//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/type/RsTypeInferenceCachingTest.kt

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// `myFixture.type(text)`.
fn type_(text: &'static str) -> impl Fn(&mut TestFixture) {
    move |fixture| {
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, text)));
    }
}

/// `myFixture.completeBasic()`.
fn complete(fixture: &mut TestFixture) {
    RsCompletionTestBase::complete_basic(fixture);
}

fn check_reinferred(
    ctx: &MethodContext<'_>,
    action: impl Fn(&mut TestFixture),
    code: &str,
    names: &[&str],
) {
    ctx.run(|fixture| {
        fixture.inline_file(code, "main.rs");
        let stamps = |fixture: &TestFixture| {
            expect_hook(
                fixture
                    .hooks()
                    .inference_timestamps(fixture.db(), fixture.file_id()),
            )
        };
        let old_stamps = stamps(fixture);
        action(fixture);
        fixture.commit_editor();
        let changed: Vec<String> = stamps(fixture)
            .into_iter()
            .filter(|(name, stamp)| {
                old_stamps
                    .iter()
                    .find(|(old_name, _)| old_name == name)
                    .is_none_or(|(_, old_stamp)| old_stamp != stamp)
            })
            .map(|(name, _)| name)
            .collect();
        assert!(
            changed == names,
            "Expected to reinfer types in {names:?}, reinferred in {changed:?} instead"
        );
    });
}

fn test_reinferred_only_current_function_after_insert(ctx: &MethodContext<'_>) {
    check_reinferred(
        ctx,
        type_("a"),
        "
        fn foo() { /*caret*/ }
        fn bar() {  }
    ",
        &["foo"],
    );
}

fn test_reinferred_only_current_function_after_remove(ctx: &MethodContext<'_>) {
    check_reinferred(
        ctx,
        type_("\u{8}"),
        "
        fn foo() { 2/*caret*/ }
        fn bar() {  }
    ",
        &["foo"],
    );
}

fn test_reinferred_only_current_function_after_replace(ctx: &MethodContext<'_>) {
    check_reinferred(
        ctx,
        type_("\u{8}a"),
        "
        fn foo() { 2/*caret*/ }
        fn bar() {  }
    ",
        &["foo"],
    );
}

fn test_nothing_reinferred_after_completion_invocation(ctx: &MethodContext<'_>) {
    check_reinferred(
        ctx,
        complete,
        "
        fn foo() { /*caret*/ }
        fn bar() {  }
    ",
        &[],
    );
}

fn test_reinferred_everything_on_structure_change_1(ctx: &MethodContext<'_>) {
    check_reinferred(
        ctx,
        type_("a"),
        "
        struct S { /*caret*/ }
        fn foo() {  }
        fn bar() {  }
    ",
        &["foo", "bar"],
    );
}

/// Unlike intellij-rust, which reinfers everything, Rover keeps changes of local items that
/// can't be seen outside of a function body local to the body (RUST-18359).
fn test_reinferred_everything_on_structure_change_2(ctx: &MethodContext<'_>) {
    check_reinferred(
        ctx,
        type_("a"),
        "
        fn foo() { struct S { /*caret*/ } }
        fn bar() {  }
    ",
        &["foo"],
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsTypeInferenceCachingTest",
        [
            test_reinferred_only_current_function_after_insert,
            test_reinferred_only_current_function_after_remove,
            test_reinferred_only_current_function_after_replace,
            test_nothing_reinferred_after_completion_invocation,
            test_reinferred_everything_on_structure_change_1,
            test_reinferred_everything_on_structure_change_2
        ]
    );
}
