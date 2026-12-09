//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/RsMacroExpansionHighlightingPassTest.kt

use rover_test_harness::harness::HighlightFlags;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported, annotation_base};

/// `checkHighlightingInsideMacro(text)`: `checkHighlighting` of `text` inside the call of an
/// identity macro.
fn check_highlighting_inside_macro(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let text = ctx.call.string(0)?;
    let code = format!(
        r#"
            macro_rules! as_is {{
                ($($ t:tt)*) => {{$($ t)*}};
            }}
            as_is! {{
                {text}
            }}
        "#
    );
    annotation_base(ctx).check_by_text_with(
        &code,
        HighlightFlags {
            ignore_extra_highlighting: true,
            ..HighlightFlags::ERRORS
        },
    );
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsMacroExpansionHighlightingPassTest",
        "checkHighlightingInsideMacro",
        check_highlighting_inside_macro,
    );
}
