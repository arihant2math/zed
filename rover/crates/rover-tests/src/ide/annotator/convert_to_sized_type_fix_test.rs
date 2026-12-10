//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/fixes/ConvertToSizedTypeFixTest.kt

use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported, annotation_base};
use rover_test_harness::util::trim_indent;

const SIZED_LANG_ITEM: &str = "#[lang = \"sized\"] trait Sized {}\n";

/// `doTest(fixName, before, after)`: `checkFixByText` with a `Sized` lang item prepended to
/// both texts.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let fix_name = ctx.call.string(0)?;
    let before = format!("{SIZED_LANG_ITEM}{}", trim_indent(ctx.call.string(1)?));
    let after = format!("{SIZED_LANG_ITEM}{}", trim_indent(ctx.call.string(2)?));
    annotation_base(ctx).check_fix_by_text(fix_name, &before, &after);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("ConvertToSizedTypeFixTest", "doTest", do_test);
}
