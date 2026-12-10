//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/search/RsUsageViewTreeTest.kt

use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

const CLASS: &str = "RsUsageViewTreeTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTestByText", do_test_by_text);
}

/// `doTestByText(code, representation)` with the usage view grouping by usage type only.
fn do_test_by_text(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let representation = ctx.call.string(1)?;
    ctx.base().run(|fixture| {
        fixture.inline_main(code);
        let marker = fixture.find_marker("^");
        assert!(marker.data.is_empty(), "Did not expect marker data");
        let actual = fixture.usage_view_tree_text_representation(marker.offset);
        assert_eq!(trim_indent(representation), trim_indent(&actual));
    });
    Ok(())
}
