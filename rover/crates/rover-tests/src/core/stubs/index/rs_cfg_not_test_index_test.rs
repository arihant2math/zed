//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/stubs/index/RsCfgNotTestIndexTest.kt

use rover_core::stubs::index::RsCfgNotTestIndex;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

use crate::psi_util::find_element_at_offset;

const CLASS: &str = "RsCfgNotTestIndexTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test);
}

/// `doTest(code)`.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    ctx.base().run(|fixture| {
        fixture.inline_main(&trim_indent(code));
        let marker = fixture.find_marker("^");
        let item = find_element_at_offset::<RsMetaItem>(fixture, marker.offset);
        let expected = marker.data == "true";
        assert_eq!(
            expected,
            RsCfgNotTestIndex::is_cfg_not_test(fixture.db(), &item)
        );
    });
    Ok(())
}
