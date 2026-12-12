//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve2/RsDefMapUpdateChangeSingleFileTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve2/RsDefMapUpdateTestBase.kt

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::register_ported;

/// `RsDefMapUpdateTestBase.doTest(action, shouldChange)`.
pub(super) fn check_def_map_update(
    fixture: &mut TestFixture,
    action: impl FnOnce(&mut TestFixture),
    should_change: bool,
) {
    let crate_root = fixture
        .find_file_in_temp_dir("main.rs")
        .expect("main.rs exists");
    let timestamp = |fixture: &TestFixture| {
        expect_hook(fixture.hooks().def_map_timestamp(fixture.db(), crate_root))
    };
    let old_stamp = timestamp(fixture);
    action(fixture);
    let changed = timestamp(fixture) != old_stamp;
    assert!(
        changed == should_change,
        "DefMap should {}rebuilt",
        if should_change { "" } else { "not " }
    );
}

/// `type(text)`: types `a` and commits the document.
fn type_a(fixture: &mut TestFixture) {
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, "a")));
    fixture.commit_editor();
}

/// `replaceFileContent(after)`: saves `after` as the text of `main.rs`, the open file.
fn replace_file_content(fixture: &mut TestFixture, after: &str) {
    fixture.write_file("main.rs", after);
}

/// `doTestChanged(action, code)` and `doTestNotChanged(action, code)` with the `type()` action.
fn do_test(ctx: &MethodContext<'_>, code: &str, should_change: bool) {
    ctx.run(|fixture| {
        fixture.inline_file(code, "main.rs");
        assert!(
            code.contains("/*caret*/") || code.contains("<caret>"),
            "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
        );
        check_def_map_update(fixture, type_a, should_change);
    });
}

/// `doTestChanged(before, after)` and `doTestNotChanged(before, after)`.
fn do_test_replace(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let should_change = match ctx.call.callee.as_str() {
        "doTestChanged" => true,
        "doTestNotChanged" => false,
        other => return Err(Unsupported::new(format!("unknown callee `{other}`"))),
    };
    let before = ctx.call.string(0)?;
    let after = ctx.call.string(1)?;
    ctx.base().run(|fixture| {
        fixture.inline_file(before, "main.rs");
        check_def_map_update(
            fixture,
            |fixture| replace_file_content(fixture, after),
            should_change,
        );
        check_def_map_update(
            fixture,
            |fixture| replace_file_content(fixture, before),
            should_change,
        );
    });
    Ok(())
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
    runner.register(
        "RsDefMapUpdateChangeSingleFileTest",
        "doTestChanged",
        do_test_replace,
    );
    runner.register(
        "RsDefMapUpdateChangeSingleFileTest",
        "doTestNotChanged",
        do_test_replace,
    );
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
