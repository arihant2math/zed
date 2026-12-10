//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/stubs/RsLazyBlockStubCreationTest.kt

use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use super::rs_lazy_block_stub_creation_test_base::{check_rust_files, collect_rust_files};

fn do_test(fixture: &TestFixture, file_tree_text: &str) {
    fixture.create_file_tree(&file_tree_from_text(file_tree_text));
    let vfs = fixture.vfs();
    let directory = vfs
        .find_file(fixture.project_dir())
        .expect("the project directory exists");
    let files = collect_rust_files(directory, &[])
        .into_iter()
        .map(|file_id| {
            let path = vfs
                .path(file_id)
                .expect("invariant: a collected file has a path");
            (path, file_id)
        });
    check_rust_files(fixture, files);
}

/// `doTest(fileTreeText)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let file_tree_text = ctx.call.string(0)?;
    ctx.base().run(|fixture| do_test(fixture, file_tree_text));
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsLazyBlockStubCreationTest", "doTest", do_test_driver);
}
