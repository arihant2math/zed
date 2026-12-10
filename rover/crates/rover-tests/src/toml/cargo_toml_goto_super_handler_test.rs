//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/CargoTomlGotoSuperHandlerTest.kt

use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::harness::perform_editor_action;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "CargoTomlGotoSuperHandlerTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkNavigationInFiles", check_navigation_in_files);
}

/// `checkNavigationInFiles(fileTreeText, expectedFilePath)`: "go to super" from the caret opens
/// a file whose path ends with `expectedFilePath`.
fn check_navigation_in_files(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let tree = file_tree_from_text(ctx.call.string(0)?);
    let expected = ctx
        .call
        .named("expectedFilePath")
        .or_else(|| ctx.call.positional().get(1).copied())
        .and_then(Arg::as_str)
        .ok_or_else(|| {
            Unsupported::new("`checkNavigationInFiles` needs an `expectedFilePath` string")
        })?;
    ctx.base().run(|fixture| {
        fixture.create_and_open_file_with_caret_marker(&tree);
        perform_editor_action(fixture, "GotoSuperMethod");
        let path = fixture.file_path();
        assert!(
            path.as_str().ends_with(expected),
            "Expected `{expected}`, actual `{path}`"
        );
    });
    Ok(())
}
