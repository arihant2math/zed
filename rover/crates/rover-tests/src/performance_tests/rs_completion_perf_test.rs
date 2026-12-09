//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsCompletionPerfTest.kt

use rover_base::stdext::profiling::{Timings, repeat_benchmark};
use rover_test_harness::fixture::{RsTestBase, TestFixture};
use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::json_runner::CorpusRunner;

const CLASS: &str = "RsCompletionPerfTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register_method(CLASS, "test completion", |ctx| {
        repeat_test(&ctx.base(), |fixture, timings| {
            fixture.configure_by_text_named("main.rs", &text());
            timings.measure("simple_completion", || {
                RsCompletionTestBase::complete_basic_all_carets(fixture, None)
            });
        });
        Ok(())
    });
    // `@ProjectDescriptor(WithStdlibRustProjectDescriptor::class)`
    runner.register_method(CLASS, "test completion with stdlib", |ctx| {
        repeat_test(&ctx.base(), |fixture, timings| {
            fixture.configure_by_text_named("main.rs", &text());
            timings.measure("completion_from_index", || {
                RsCompletionTestBase::complete_basic_all_carets(fixture, None)
            });
        });
        Ok(())
    });
}

/// Runs `f` in a fresh fixture for every benchmark iteration.
fn repeat_test(base: &RsTestBase, f: impl Fn(&mut TestFixture, &mut Timings)) {
    base.run(|fixture| {
        let mut fixture = Some(fixture);
        repeat_benchmark(10, 10, |timings| match fixture.take() {
            Some(fixture) => f(fixture, timings),
            None => f(&mut base.set_up(), timings),
        });
    });
}

/// `fn main() {a<caret>;b<caret>;...Z<caret>;}`.
fn text() -> String {
    let carets: String = ('a'..='z')
        .chain('A'..='Z')
        .map(|it| format!("{it}<caret>;"))
        .collect();
    format!("fn main() {{{carets}}}")
}
