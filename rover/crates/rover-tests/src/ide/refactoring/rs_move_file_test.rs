//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/move/RsMoveFileTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/move/RsMoveFileTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/move/RsMoveFileVisibilityTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/move/RsMoveMultipleFilesTest.kt

use rover_db::Change;
use rover_test_harness::file_tree::{FileTree, file_tree_from_directory, file_tree_from_text};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::golden::GoldenDir;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{Arg, Call, CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::kotlin_dsl::parse_lambda;
use rover_test_harness::util::camel_or_words_to_snake;

use rover_base::vfs::VfsPath;

use crate::engine::{can_move_files, move_files};

const CLASS: &str = "RsMoveFileTestBase";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", move_file_driver);
    runner.register(CLASS, "doTestExpectError", move_file_driver);
    runner.register_non_literal(CLASS, "doTest", move_file_driver);
    runner.register_non_literal(CLASS, "doTestExpectError", move_file_driver);
    runner.register_non_literal(CLASS, "expectConflicts", wrapper_driver);
    runner.register_non_literal(CLASS, "withTestDialog", wrapper_driver);
    runner.register(
        "RsMoveMultipleFilesTest",
        "checkCantMove",
        check_cant_move_driver,
    );
}

/// `checkCantMove(elementsToMove, targetDirectory, before)`: the move handler refuses the move.
fn check_cant_move_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let elements = literal_strings(call.positional().first().copied())?;
    let target = call.string(1)?.to_owned();
    let before = file_tree_from_text(call.string(2)?);
    ctx.base().run(|fixture| {
        fixture.create_file_tree(&before);
        let (elements, target) = elements_to_move_and_target_directory(fixture, &elements, &target);
        assert!(
            !can_move_files(fixture.db(), &elements, &target),
            "Expected the move to be refused"
        );
    });
    Ok(())
}

fn literal_strings(arg: Option<&Arg>) -> Result<Vec<String>, Unsupported> {
    Ok(arg
        .and_then(|it| it.as_strings())
        .ok_or_else(|| Unsupported::new("the elements to move are not literal"))?
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// How the move is run: inside `expectConflicts { }` or `withTestDialog(TestDialog.OK) { }`.
#[derive(Debug, Clone, Copy, Default)]
struct Mode {
    expect_conflicts: bool,
    accept_dialogs: bool,
}

/// `expectConflicts { ... }` and `withTestDialog(TestDialog.OK) { ... }` around a single move.
fn wrapper_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let mode = match call.callee.as_str() {
        "expectConflicts" => Mode {
            expect_conflicts: true,
            ..Mode::default()
        },
        _ => match call.positional().first().and_then(|it| it.symbol_name()) {
            Some("OK") => Mode {
                accept_dialogs: true,
                ..Mode::default()
            },
            other => {
                return Err(Unsupported::new(format!(
                    "unsupported test dialog {other:?}"
                )));
            }
        },
    };
    let lambda = call
        .positional()
        .last()
        .and_then(|it| it.as_code())
        .ok_or_else(|| Unsupported::new("no lambda"))?;
    let body = parse_lambda(lambda)?;
    let [chain] = body.as_slice() else {
        return Err(Unsupported::new("expected a single move"));
    };
    let [inner] = chain.as_slice() else {
        return Err(Unsupported::new("expected a single move"));
    };
    run_move(ctx, &inner.to_call()?, mode)
}

fn move_file_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    run_move(ctx, ctx.call, Mode::default())
}

/// `doTest(elementsToMove, targetDirectory, before, after, searchForReferences)` and
/// `doTestExpectError(elementsToMove, targetDirectory, source)`.
fn run_move(ctx: &DriverContext<'_>, call: &Call, mode: Mode) -> Result<(), Unsupported> {
    let positional = call.positional();
    let elements = literal_strings(positional.first().copied())?;
    let target = call.string(1)?.to_owned();
    let search_for_references = call
        .named("searchForReferences")
        .or_else(|| positional.get(4).copied())
        .map_or(Some(true), Arg::as_bool)
        .ok_or_else(|| Unsupported::new("`searchForReferences` is not literal"))?;
    let (before, after) = match call.callee.as_str() {
        "doTest" if positional.len() >= 4 => (
            file_tree_from_text(call.string(2)?),
            Some(file_tree_from_text(call.string(3)?)),
        ),
        "doTest" => {
            let (before, after) = test_data_directories(ctx)?;
            (before, Some(after))
        }
        "doTestExpectError" => (file_tree_from_text(call.string(2)?), None),
        other => return Err(Unsupported::new(format!("unknown move `{other}`"))),
    };
    ctx.base().run(|fixture| {
        fixture.create_file_tree(&before);
        perform_move(fixture, &elements, &target, search_for_references, mode);
        if let Some(after) = &after {
            after.assert_equals(fixture.db(), fixture.project_dir());
        }
    });
    Ok(())
}

/// The trees of `checkByDirectory { }`: the `<testName>/before` and `<testName>/after`
/// directories below the `dataPath` of the class.
fn test_data_directories(ctx: &DriverContext<'_>) -> Result<(FileTree, FileTree), Unsupported> {
    let data_path = ctx
        .file
        .overridden_string_property("dataPath")
        .ok_or_else(|| Unsupported::new("`checkByDirectory` without a literal `dataPath`"))?;
    let directory = GoldenDir::new(&data_path)
        .path()
        .join(camel_or_words_to_snake(
            ctx.method
                .name
                .strip_prefix("test")
                .unwrap_or(&ctx.method.name),
        ));
    Ok((
        file_tree_from_directory(&directory.join("before")),
        file_tree_from_directory(&directory.join("after")),
    ))
}

/// `performMove(rootDirectory, elementsToMove, targetDirectory, searchForReferences)`.
#[track_caller]
fn perform_move(
    fixture: &mut TestFixture,
    elements: &[String],
    target_directory: &str,
    search_for_references: bool,
    mode: Mode,
) {
    let (elements, target) =
        elements_to_move_and_target_directory(fixture, elements, target_directory);
    let conflicts = expect_hook(move_files(
        fixture.db(),
        &elements,
        &target,
        search_for_references,
        mode.accept_dialogs,
    ));
    if mode.expect_conflicts {
        assert!(!conflicts.is_empty(), "Expected conflicts");
    } else if !mode.accept_dialogs {
        assert!(conflicts.is_empty(), "Unexpected conflicts: {conflicts:?}");
    }
}

/// `getElementsToMoveAndTargetDirectory`: the paths of `elements` and of `target_directory`,
/// which is created if missing.
#[track_caller]
fn elements_to_move_and_target_directory(
    fixture: &mut TestFixture,
    elements: &[String],
    target_directory: &str,
) -> (Vec<VfsPath>, VfsPath) {
    let elements: Vec<_> = elements
        .iter()
        .map(|it| {
            let path = fixture.path(it);
            assert!(fixture.vfs().find_file(&path).is_some(), "No `{it}`");
            path
        })
        .collect();
    let target = if target_directory == "." {
        fixture.project_dir().clone()
    } else {
        fixture.path(target_directory)
    };
    if fixture.vfs().find_file(&target).is_none() {
        fixture
            .vfs()
            .create_directory(&target)
            .unwrap_or_else(|error| panic!("cannot create {target}: {error}"));
        let mut change = Change::new();
        change.reload_file(target.clone());
        fixture
            .db()
            .apply_change(change)
            .unwrap_or_else(|error| panic!("cannot create {target}: {error}"));
    }
    (elements, target)
}
