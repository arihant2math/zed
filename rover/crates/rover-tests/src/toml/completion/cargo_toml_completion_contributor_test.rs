//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/CargoTomlCompletionContributorTest.kt

use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn check_completions(ctx: &MethodContext<'_>, text: &str, expected: &[&str]) {
    ctx.run(|fixture| {
        fixture.configure_by_text_named("Cargo.toml", text);
        let completions = RsCompletionTestBase::complete_basic(fixture)
            .expect("completeBasic returned null: the only variant was inserted");
        assert_eq!(completions, expected);
    });
}

fn test_complete_top_level(ctx: &MethodContext<'_>) {
    check_completions(
        ctx,
        "[dep<caret>]",
        &["dependencies", "build-dependencies", "dev-dependencies"],
    );
}

fn test_complete_licenses(ctx: &MethodContext<'_>) {
    check_completions(
        ctx,
        "license=\"<caret>\"",
        &[
            "AGPL-3",
            "Apache-2.0",
            "BSD-2",
            "BSD-3",
            "BSL-1",
            "CC0-1",
            "EPL-2",
            "GPL-2",
            "GPL-3",
            "LGPL-2",
            "MIT",
            "MPL-2",
        ],
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "CargoTomlCompletionContributorTest",
        [test_complete_top_level, test_complete_licenses]
    );
}
