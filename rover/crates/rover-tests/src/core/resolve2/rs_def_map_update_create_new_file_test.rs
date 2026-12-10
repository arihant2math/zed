//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve2/RsDefMapUpdateCreateNewFileTest.kt

use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use super::rs_def_map_update_change_single_file_test::check_def_map_update;

/// `doTest(fileToCreate, before, shouldChange)`: creates the file tree `before`, then checks
/// whether creating the empty file `fileToCreate` in its root rebuilds the def map.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let file_to_create = ctx.call.string(0)?;
    let before = ctx.call.string(1)?;
    let should_change = ctx
        .call
        .named_bool("shouldChange")
        .or_else(|| ctx.call.positional().get(2).and_then(|it| it.as_bool()))
        .unwrap_or(true);
    ctx.base().run(|fixture| {
        fixture.create_file_tree(&file_tree_from_text(before));
        check_def_map_update(
            fixture,
            |fixture| {
                fixture.write_file(file_to_create, "");
            },
            should_change,
        );
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsDefMapUpdateCreateNewFileTest", "doTest", do_test);
}
