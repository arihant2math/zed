//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/RsDoctestAnnotatorTest.kt

use rover_test_harness::harness::{HighlightFlags, RsAnnotatorTestBase};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_margin;

/// `doTest(code)`: `checkByFileTree` of `code` as the caret file `lib.rs`, checking infos but
/// not warnings.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let base = RsAnnotatorTestBase::with_annotators(&["RsDoctestAnnotator"])
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    base.check_by_file_tree(
        &format!("//- lib.rs\n/*caret*/{}", trim_margin(code)),
        HighlightFlags {
            check_warn: false,
            check_info: true,
            check_weak_warn: false,
            ignore_extra_highlighting: false,
        },
        true,
    );
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsDoctestAnnotatorTest", "doTest", do_test);
}
