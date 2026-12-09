//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsCompletionTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_no_macro_completion_in_item_element_definition(ctx: &MethodContext<'_>) {
    for item_keyword in ["fn", "struct", "enum", "union", "trait", "type", "impl"] {
        let code = format!(
            "
                macro_rules! foo_bar {{ () => () }}
                {item_keyword} Foo f/*caret*/
            "
        );
        ctx.call_str("checkNoCompletion", &[&code]);
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsCompletionTest",
        [test_no_macro_completion_in_item_element_definition]
    );
}
