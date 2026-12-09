//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/structure/RsVisibilitySorterTest.kt

use rover_ide::structure::RsVisibilitySorter;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::{trim_indent, trim_margin};

use super::rs_structure_view_toggleable_action_test::do_test;

/// The expected tree of `tree`'s items declared in `mod foo` of `main.rs`.
fn wrap_tree(tree: &str) -> String {
    let mut wrapped = String::from("|-main.rs visibility=none\n| -foo visibility=private");
    for line in trim_margin(tree).lines() {
        wrapped.push_str("\n|  ");
        wrapped.push_str(line);
    }
    wrapped
}

/// `test(code, disabled, enabled)`: `doTest` on `code` wrapped in `mod foo`.
fn test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (code, disabled, enabled) = (
        ctx.call.string(0)?,
        ctx.call.string(1)?,
        ctx.call.string(2)?,
    );
    do_test(
        ctx,
        RsVisibilitySorter::ID,
        &format!("mod foo {{ {} }}", trim_indent(code)),
        &wrap_tree(disabled),
        &wrap_tree(enabled),
    );
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsVisibilitySorterTest", "test", test_driver);
}
