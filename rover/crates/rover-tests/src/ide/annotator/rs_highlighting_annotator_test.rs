//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/RsHighlightingAnnotatorTest.kt

use std::sync::Arc;

use rover_ide::todo::rs_todo_searcher::{IndexPattern, IndexPatternProvider};
use rover_test_harness::harness::HighlightFlags;
use rover_test_harness::json_runner::{
    CorpusRunner, DriverContext, MethodContext, Unsupported, annotation_base,
};
use rover_test_harness::register_ported;

/// `TodoConfiguration` with no TODO patterns.
struct NoTodoPatterns;

impl IndexPatternProvider for NoTodoPatterns {
    fn index_patterns(&self) -> Vec<IndexPattern> {
        Vec::new()
    }
}

/// `withoutTodoHighlighting`.
fn without_todo_highlighting<'a>(ctx: &MethodContext<'a>) -> MethodContext<'a> {
    ctx.with_set_up(|fixture| {
        let provider: Arc<dyn IndexPatternProvider + Send + Sync> = Arc::new(NoTodoPatterns);
        fixture.db().register_service(provider);
    })
}

fn test_highlight_todo_macro_when_todo_highlighting_disabled(ctx: &MethodContext<'_>) {
    without_todo_highlighting(ctx).call_str(
        "checkHighlighting",
        &["
            fn main() {
                <MACRO>todo</MACRO><MACRO>!</MACRO>(\"\");
            }
        "],
    );
}

/// `checkHighlighting(text)`: errors only, extra highlighting ignored.
const CHECK_HIGHLIGHTING: HighlightFlags = HighlightFlags {
    ignore_extra_highlighting: true,
    ..HighlightFlags::ERRORS
};

/// The text of `checkHighlightingInsideMacroCall`: `text` inside an identity macro call.
fn inside_macro_call(text: &str) -> String {
    format!(
        "
            macro_rules! as_is {{
                ($($ t:tt)*) => {{$($ t)*}};
            }}
            as_is! {{
                {text}
            }}
        "
    )
}

/// `checkHighlightingWithMacro`.
fn check_highlighting_with_macro(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let text = ctx.call.string(0)?;
    let base = annotation_base(ctx);
    base.check_by_text_with(text, CHECK_HIGHLIGHTING);
    base.check_by_text_with(&inside_macro_call(text), CHECK_HIGHLIGHTING);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsHighlightingAnnotatorTest",
        "checkHighlightingWithMacro",
        check_highlighting_with_macro,
    );
    register_ported!(
        runner,
        "RsHighlightingAnnotatorTest",
        [test_highlight_todo_macro_when_todo_highlighting_disabled]
    );
}
