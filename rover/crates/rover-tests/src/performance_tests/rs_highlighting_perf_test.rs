//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsHighlightingPerfTest.kt

use rover_base::ids::FileId;
use rover_base::stdext::profiling::{Timings, repeat_benchmark};
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::RsFunctionExt;
use rover_core::psi::rs_psi_manager::rust_psi_manager;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::hooks::{HighlightRequest, MacroExpansionScope, expect_hook};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::{RealProjectInfo, RsRealProjectTestBase, open_real_project};
use rover_test_harness::toolchain::ToolchainFixture;

use super::{ProjectFileTest, reference_elements, resolve_all};

const CLASS: &str = "RsHighlightingPerfTest";

pub fn register(runner: &mut CorpusRunner) {
    let tests: [ProjectFileTest; 3] = [
        (
            "test highlighting Cargo",
            RealProjectInfo::cargo,
            "src/cargo/core/resolver/mod.rs",
        ),
        (
            "test highlighting mysql_async",
            RealProjectInfo::mysql_async,
            "src/conn/mod.rs",
        ),
        (
            "test highlighting mysql_async 2",
            RealProjectInfo::mysql_async,
            "src/connection_like/mod.rs",
        ),
    ];
    for (method, info, file_path) in tests {
        runner.register_method(CLASS, method, move |ctx| {
            let base = RsRealProjectTestBase::new(ctx.base());
            repeat_test(&base, |f, timings| {
                highlight_project_file(f, &info(), file_path, timings);
            });
            Ok(())
        });
    }
}

/// Runs `f` with all macros expanded in a fresh fixture for every benchmark iteration.
fn repeat_test(base: &RsRealProjectTestBase, f: impl Fn(&mut ToolchainFixture, &mut Timings)) {
    let name = base.name().to_owned();
    base.run(|fixture| {
        println!("{}:", name.strip_prefix("test ").unwrap_or(&name));
        let mut fixture = Some(fixture);
        repeat_benchmark(10, 10, |timings| {
            let mut run = |fixture: &mut ToolchainFixture| {
                expect_hook(fixture.hooks().set_macro_expansion_scope(
                    fixture.db(),
                    MacroExpansionScope::All,
                    &name,
                ));
                f(fixture, timings);
            };
            match fixture.take() {
                Some(fixture) => run(fixture),
                None => run(&mut base.toolchain_base().set_up()),
            }
        });
    });
}

fn highlight_project_file(
    f: &mut ToolchainFixture,
    info: &RealProjectInfo,
    file_path: &str,
    timings: &mut Timings,
) {
    if open_real_project(f, info).is_none() {
        return;
    }

    let file = f.configure_from_temp_project_file(file_path);
    let db = f.db().clone();

    let modification_count = current_psi_modification_count(&db);

    let refs = timings.measure("collecting", || reference_elements(&db, file));

    timings.measure("resolve", || resolve_all(&db, &refs));
    timings.measure("highlighting", || {
        expect_hook(f.hooks().highlight(&db, file, &HighlightRequest::default()))
    });

    assert_eq!(
        modification_count,
        current_psi_modification_count(&db),
        "PSI changed during resolve and highlighting, resolve might be double counted"
    );

    timings.measure("resolve_cached", || resolve_all(&db, &refs));

    let end = TextSize::of(f.file_text().as_str());
    let added = "fn foo() {}";
    f.editor_mut()
        .insert_string(end, added)
        .unwrap_or_else(|error| panic!("cannot add a function: {error}"));
    f.commit_editor();
    f.editor_mut()
        .delete_string(TextRange::at(end, TextSize::of(added)))
        .unwrap_or_else(|error| panic!("cannot delete the function: {error}"));
    f.commit_editor();

    timings.measure("resolve_after_workspace_modification", || {
        resolve_all(&db, &refs)
    });

    rust_psi_manager(&db).inc_rust_structure_modification_count(&db);

    timings.measure("resolve_after_deps_modification", || {
        resolve_all(&db, &refs)
    });

    let hooks = f.hooks().clone();
    for index in 0..functions(&db, file).len() {
        let Some(offset) = last_stmt_offset(&db, file, index) else {
            continue;
        };
        f.editor_mut().move_caret_to_offset(offset);
        f.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, "2+2;")));
        f.commit_editor();

        timings.measure_average("resolve_after_typing", || resolve_all(&db, &refs));
    }

    for index in 0..functions(&db, file).len() {
        let Some(offset) = last_stmt_offset(&db, file, index) else {
            continue;
        };
        f.editor_mut().move_caret_to_offset(offset);
        // replace to `type("Hash;")` to make it 10x slower
        f.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, "HashMa;")));
        f.editor_mut().move_caret_relatively(-1);
        timings.measure_average("completion", || RsCompletionTestBase::complete_basic(f));
    }
}

/// `myFixture.file.descendantsOfType<RsFunction>()`.
fn functions(db: &RoverDb, file: FileId) -> Vec<PsiNode<RsFunction>> {
    let Some(root) = db.rust_syntax(file) else {
        return Vec::new();
    };
    root.descendants()
        .filter_map(|node| PsiNode::<RsFunction>::from_psi_node(PsiNode::new(RsNode::from(node))))
        .collect()
}

/// The offset of the last statement of the body of the `index`th function of the file, as
/// the file is now: `it.block?.stmtList?.lastOrNull()?.textOffset`.
fn last_stmt_offset(db: &RoverDb, file: FileId, index: usize) -> Option<TextSize> {
    let function = functions(db, file).into_iter().nth(index)?;
    let stmt = function.block(db)?.stmt_list(db).into_iter().last()?;
    Some(stmt.text_range().start())
}

/// `PsiModificationTracker.getInstance(project).modificationCount`.
fn current_psi_modification_count(db: &RoverDb) -> u64 {
    db.revisions().psi_rev().0
}
