//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsCompletionTest.kt

use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// Tests expecting `FnMut` or `FnOnce` to be the only completion of their name; since Rust 1.85
/// the prelude also has `AsyncFnMut` and `AsyncFnOnce`, which match it in the middle.
const FN_TRAIT_COMPLETION_TESTS: &[&str] = &[
    "test complete parentheses for FnMut trait",
    "test complete parentheses for FnOnce trait",
    "test move cursor if parentheses of Fn trait already exist",
];

fn skip_test_reason(base: &RsTestBase) -> Option<String> {
    if !FN_TRAIT_COMPLETION_TESTS.contains(&base.name()?) {
        return None;
    }
    let version = base.effective_descriptor().0.rustc_info()?.version?.semver;
    ((version.major, version.minor) >= (1, 85)).then(|| {
        format!("the prelude of the Rust {version} standard library has `AsyncFn*` traits")
    })
}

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
    runner.register_skip_reason("RsCompletionTest", skip_test_reason);
}
