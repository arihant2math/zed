//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/RsHighlightingAnnotatorTest.kt

use std::sync::Arc;

use rover_ide::todo::rs_todo_searcher::{IndexPattern, IndexPatternProvider};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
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

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsHighlightingAnnotatorTest",
        [test_highlight_todo_macro_when_todo_highlighting_disabled]
    );
}
