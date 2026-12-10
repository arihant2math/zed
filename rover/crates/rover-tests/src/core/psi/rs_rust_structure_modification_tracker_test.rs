//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsRustStructureModificationTrackerTest.kt

use rover_core::psi::rs_psi_manager::rust_psi_manager;
use rover_core::resolve2::def_map_service::DefMapServiceExt;
use rover_db::{Change, StructureChange};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::text_edit::TextEdit;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{
    Arg, CorpusRunner, DriverContext, MethodContext, Unsupported,
};
use rover_test_harness::register_ported;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TestAction {
    Inc,
    NotInc,
}

impl TestAction {
    fn from_arg(arg: Option<&Arg>) -> Result<TestAction, Unsupported> {
        match arg.and_then(Arg::symbol_name) {
            Some("INC") => Ok(TestAction::Inc),
            Some("NOT_INC") => Ok(TestAction::NotInc),
            _ => Err(Unsupported::new(format!("unknown test action {arg:?}"))),
        }
    }

    #[track_caller]
    fn check(self, new_value: u64, old_value: u64, mod_tracker_name: &str) {
        let (holds, comment) = match self {
            TestAction::Inc => (
                new_value > old_value,
                "expected to be incremented, but it remained the same",
            ),
            TestAction::NotInc => (
                new_value == old_value,
                "expected to remain the same, but it was incremented",
            ),
        };
        assert!(holds, "{mod_tracker_name} {comment}");
    }
}

/// The `rustStructureModificationTracker` and `rustStructureModificationTrackerInDependencies`
/// counts.
fn mod_counts(fixture: &TestFixture) -> (u64, u64) {
    let revisions = fixture.db().revisions();
    (
        revisions.rust_structure_tracker().get(),
        revisions.deps_structure_tracker().get(),
    )
}

fn check_mod_count(
    fixture: &mut TestFixture,
    op: TestAction,
    deps_op: TestAction,
    action: impl FnOnce(&mut TestFixture),
) {
    check_mod_count_with(fixture, |_| op, deps_op, action);
}

/// Like [`check_mod_count`], with the expected change of the tracker determined after `action`.
fn check_mod_count_with(
    fixture: &mut TestFixture,
    op: impl FnOnce(&TestFixture) -> TestAction,
    deps_op: TestAction,
    action: impl FnOnce(&mut TestFixture),
) {
    fixture.commit_editor();
    let db = fixture.db().clone();
    db.def_map_service()
        .update_def_map_for_all_crates(&db, false);
    let (old_count, old_count_in_deps) = mod_counts(fixture);
    action(fixture);
    fixture.commit_editor();

    let (count, count_in_deps) = mod_counts(fixture);
    op(fixture).check(count, old_count, "rustStructureModificationTracker");
    deps_op.check(
        count_in_deps,
        old_count_in_deps,
        "rustStructureModificationTrackerInDependencies",
    );
}

/// `myFixture.type(text)`.
fn type_text(fixture: &mut TestFixture, text: &str) {
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, text)));
}

/// Unlike intellij-rust, Rover keeps changes of the local items of a function body that can't
/// be seen outside of the body (functions, structs, enums, constants and plain `use` items)
/// local to the body (RUST-18359), so such a change does not increment the tracker.
fn check_mod_count_by_typing(fixture: &mut TestFixture, op: TestAction, code: &str, text: &str) {
    let file = fixture.inline_main(code);
    assert!(
        code.contains("/*caret*/") || code.contains("<caret>"),
        "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
    );
    let db = fixture.db().clone();
    let old_tree = std::cell::RefCell::new(None);
    let expected = |_: &TestFixture| {
        let (Some(old), Some(new)) = (old_tree.borrow().clone(), db.rust_syntax(file)) else {
            return op;
        };
        match rust_psi_manager(&db).classify_change(file, Some(&old), &new) {
            StructureChange::Local { scopes } if op == TestAction::Inc && !scopes.is_empty() => {
                TestAction::NotInc
            }
            _ => op,
        }
    };
    check_mod_count_with(fixture, expected, TestAction::NotInc, |fixture| {
        *old_tree.borrow_mut() = fixture.db().rust_syntax(file);
        type_text(fixture, text)
    });
}

/// `doTest(op, code, text = "a")` and `checkModCount(op, code, text)`.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let op = TestAction::from_arg(call.positional().first().copied())?;
    let code = call.string(1)?;
    let wrapped = match call.callee.as_str() {
        "doTest" => true,
        "checkModCount" => false,
        other => return Err(Unsupported::new(format!("unknown callee `{other}`"))),
    };
    let text = match call.optional_string(2) {
        Some(text) => text,
        None if wrapped => "a",
        None => call.string(2)?,
    };
    ctx.base().run(|fixture| {
        check_mod_count_by_typing(fixture, op, code, text);
        if wrapped {
            let wrapped_code = format!(
                "
            fn wrapped() {{
                {code}
            }}
        "
            );
            check_mod_count_by_typing(fixture, op, &wrapped_code, text);
        }
    });
    Ok(())
}

#[track_caller]
fn apply_change(fixture: &TestFixture, change: Change) {
    fixture
        .db()
        .apply_change(change)
        .unwrap_or_else(|error| panic!("cannot apply the change: {error}"));
}

fn test_vfs_file_change(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.create_and_open_file_with_caret_marker(&file_tree_from_text(
            "
        //- main.rs
            mod foo;
              //^
        //- foo.rs
            // fn bar() {}
        ",
        ));
        check_mod_count(fixture, TestAction::Inc, TestAction::NotInc, |fixture| {
            let file = fixture
                .find_file_in_temp_dir("foo.rs")
                .expect("foo.rs exists");
            let text = fixture.db().file_text(file).expect("foo.rs has a text");
            fixture.write_file("foo.rs", &text.replace("//", ""));
        });
    });
}

fn check_vfs_removal(ctx: &MethodContext<'_>, tree: &str, removed: &str) {
    ctx.run(|fixture| {
        fixture.create_and_open_file_with_caret_marker(&file_tree_from_text(tree));
        check_mod_count(fixture, TestAction::Inc, TestAction::Inc, |fixture| {
            let mut change = Change::new();
            change.delete_file(fixture.path(removed));
            apply_change(fixture, change);
        });
    });
}

fn test_vfs_file_removal(ctx: &MethodContext<'_>) {
    check_vfs_removal(
        ctx,
        "
        //- main.rs
            mod foo;
              //^
        //- foo.rs
            fn bar() {}
        ",
        "foo.rs",
    );
}

fn test_vfs_directory_removal(ctx: &MethodContext<'_>) {
    check_vfs_removal(
        ctx,
        "
        //- main.rs
            mod foo;
              //^
        //- foo/mod.rs
            fn bar() {}
        ",
        "foo",
    );
}

fn test_vfs_file_rename(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.create_and_open_file_with_caret_marker(&file_tree_from_text(
            "
        //- main.rs
            mod foo;
              //^
            mod bar;
        //- foo.rs
            fn bar() {}
        ",
        ));
        check_mod_count(fixture, TestAction::Inc, TestAction::NotInc, |fixture| {
            let file = fixture
                .find_file_in_temp_dir("foo.rs")
                .expect("foo.rs exists");
            let text = fixture.db().file_text(file).expect("foo.rs has a text");
            let mut change = Change::new();
            change
                .delete_file(fixture.path("foo.rs"))
                .set_file_text(fixture.path("bar.rs"), text);
            apply_change(fixture, change);
        });
    });
}

fn test_delete_use_item_via_psi(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.inline_main(
            "
            use foo::bar;
        ",
        );
        check_mod_count(fixture, TestAction::Inc, TestAction::NotInc, |fixture| {
            let file = fixture.file_id();
            let root = fixture.db().rust_syntax(file).expect("main.rs is parsed");
            let use_item = root
                .descendants()
                .find(|node| node.kind() == SyntaxKind::USE_ITEM.raw())
                .expect("main.rs has a use item");
            let range = use_item.text_range();
            let mut change = Change::new();
            change.edit_file(file, TextEdit::delete(range));
            apply_change(fixture, change);
        });
    });
}

pub fn register(runner: &mut CorpusRunner) {
    for callee in ["doTest", "checkModCount"] {
        runner.register("RsRustStructureModificationTrackerTest", callee, do_test);
    }
    register_ported!(
        runner,
        "RsRustStructureModificationTrackerTest",
        [
            test_vfs_file_change,
            test_vfs_file_removal,
            test_vfs_directory_removal,
            test_vfs_file_rename,
            test_delete_use_item_via_psi,
        ]
    );
}
