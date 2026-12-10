//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/navigation/goto/RsGotoSuperHandlerTest.kt

use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFile;
use rover_ide::navigation::goto::goto_super_targets;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::{check_caret_move, perform_editor_action};
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

const CLASS: &str = "RsGotoSuperHandlerTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkNavigation", check_navigation);
    runner.register(CLASS, "checkNavigationInFiles", check_navigation_in_files);
    runner.register(
        CLASS,
        "checkMultiNavigationInFiles",
        check_multi_navigation_in_files,
    );
}

/// `checkNavigation(code)`: `checkCaretMove` of the Rust `GOTO_SUPER` handler.
fn check_navigation(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    check_caret_move(&ctx.base(), code, |fixture| {
        perform_editor_action(fixture, "GotoSuperMethod")
    });
    Ok(())
}

/// `checkNavigationInFiles(fileTreeText, expected)`.
fn check_navigation_in_files(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let tree = ctx.call.string(0)?;
    let expected = ctx
        .call
        .named("expected")
        .or_else(|| ctx.call.positional().get(1).copied())
        .and_then(Arg::as_str)
        .ok_or_else(|| Unsupported::new("`checkNavigationInFiles` needs an `expected` string"))?;
    run_multi_navigation_in_files(ctx, tree, vec![expected.to_owned()]);
    Ok(())
}

/// `checkMultiNavigationInFiles(fileTreeText, vararg expected)`.
fn check_multi_navigation_in_files(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let tree = ctx.call.string(0)?;
    let expected = ctx.call.positional()[1..]
        .iter()
        .map(|arg| arg.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            Unsupported::new("`checkMultiNavigationInFiles` needs string expectations")
        })?;
    run_multi_navigation_in_files(ctx, tree, expected);
    Ok(())
}

fn run_multi_navigation_in_files(ctx: &DriverContext<'_>, tree: &str, expected: Vec<String>) {
    let tree = file_tree_from_text(tree);
    ctx.base().run(|fixture| {
        fixture.create_and_open_file_with_caret_marker(&tree);
        check_targets(fixture, &expected);
    });
}

#[track_caller]
fn check_targets(fixture: &TestFixture, expected: &[String]) {
    let db = fixture.db();
    let file = RsFile::from_file_id(db, fixture.file_id()).expect("the opened file is a Rust file");
    let mut actual: Vec<String> = goto_super_targets(db, &file.psi())
        .into_iter()
        .map(|target| {
            let text = db
                .file_text(target.file_id)
                .expect("navigation targets are in files");
            text[target.full_range].to_owned()
        })
        .collect();
    actual.sort();
    let mut expected: Vec<String> = expected.iter().map(|it| trim_indent(it)).collect();
    expected.sort();
    assert_eq!(expected, actual);
}
