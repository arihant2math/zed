//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/CargoTomlCompletionTestBase.kt

use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::harness::CargoTomlTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "CargoTomlCompletionTestBase";

fn base(ctx: &DriverContext<'_>) -> CargoTomlTestBase {
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
}

fn do_single_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    base(ctx).do_single_completion(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

fn do_single_completion_by_file_tree(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let tree = file_tree_from_text(ctx.call.string(0)?);
    base(ctx).do_single_completion_by_tree(&tree, ctx.call.string(1)?);
    Ok(())
}

fn check_no_completion(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    base(ctx).check_no_completion(ctx.call.string(0)?);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doSingleCompletion", do_single_completion);
    runner.register(
        CLASS,
        "doSingleCompletionByFileTree",
        do_single_completion_by_file_tree,
    );
    runner.register(CLASS, "checkNoCompletion", check_no_completion);
}
