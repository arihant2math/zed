//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/structure/RsStructureViewToggleableActionTest.kt

use rover_ide::structure::{RsMacroExpandedFilter, RsVisibilitySorter};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_margin;

use super::rs_structure_view_test_base::{assert_tree_equal, do_test_structure_view};

/// The sorter or filter named by the `actionId` the test class overrides.
fn action_id(ctx: &DriverContext<'_>) -> Result<&'static str, Unsupported> {
    let value = ctx
        .file
        .overridden_property_value("actionId")
        .ok_or_else(|| Unsupported::new("no `actionId` override"))?;
    match value.as_str() {
        "RsVisibilitySorter.ID" => Ok(RsVisibilitySorter::ID),
        "RsMacroExpandedFilter.ID" => Ok(RsMacroExpandedFilter::ID),
        _ => Err(Unsupported(format!("unknown `actionId` `{value}`"))),
    }
}

/// `doTest(code, disabled, enabled)`: the tree with the action toggled off, then on.
pub fn do_test(
    ctx: &DriverContext<'_>,
    action_id: &str,
    code: &str,
    disabled: &str,
    enabled: &str,
) {
    let (disabled, enabled) = (trim_margin(disabled), trim_margin(enabled));
    do_test_structure_view(ctx, code, "main.rs", |component| {
        component.set_action_active(action_id, false);
        assert_tree_equal(component, &disabled);
        component.set_action_active(action_id, true);
        assert_tree_equal(component, &enabled);
    });
}

fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let action_id = action_id(ctx)?;
    let (code, disabled, enabled) = (
        ctx.call.string(0)?,
        ctx.call.string(1)?,
        ctx.call.string(2)?,
    );
    do_test(ctx, action_id, code, disabled, enabled);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsStructureViewToggleableActionTest",
        "doTest",
        do_test_driver,
    );
}
