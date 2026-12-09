//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve2/RsDefMapUpdateChangeSingleFileTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve2/RsDefMapUpdateTestBase.kt

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// `type(text)`: types `a` and commits the document.
fn type_a(fixture: &mut TestFixture) {
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, "a")));
    fixture.commit_editor();
}

/// `RsDefMapUpdateTestBase.doTest(action, shouldChange)` after `InlineFile(code).withCaret()`.
fn do_test(ctx: &MethodContext<'_>, code: &str, should_change: bool) {
    ctx.run(|fixture| {
        fixture.inline_file(code, "main.rs");
        let crate_root = fixture
            .find_file_in_temp_dir("main.rs")
            .expect("main.rs exists");
        let timestamp = |fixture: &TestFixture| {
            expect_hook(fixture.hooks().def_map_timestamp(fixture.db(), crate_root))
        };
        let old_stamp = timestamp(fixture);
        type_a(fixture);
        let changed = timestamp(fixture) != old_stamp;
        assert!(
            changed == should_change,
            "DefMap should {}rebuilt",
            if should_change { "" } else { "not " }
        );
    });
}

fn test_edit_function_body(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        "
        fn foo() {/*caret*/}
    ",
        false,
    );
}

fn test_edit_function_name(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        "
        fn foo/*caret*/(x: i32) {}
    ",
        true,
    );
}

fn test_edit_function_arg_name(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        "
        fn foo(x/*caret*/: i32) {}
    ",
        false,
    );
}

fn test_edit_function_arg_type(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        "
        fn foo(x: /*caret*/i32) {}
    ",
        false,
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsDefMapUpdateChangeSingleFileTest",
        [
            test_edit_function_body,
            test_edit_function_name,
            test_edit_function_arg_name,
            test_edit_function_arg_type
        ]
    );
}
