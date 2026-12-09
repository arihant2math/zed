//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/filters/RsDbgFilterTest.kt

use rover_ide::runconfig::filters::RsDbgFilter;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use super::highlight_filter_test_base::{check_highlights, run};

fn filter(fixture: &TestFixture) -> RsDbgFilter {
    RsDbgFilter::new(fixture.project_dir().clone())
}

fn test_empty_dbg(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_highlights(
            fixture.db(),
            &filter(fixture),
            "[src/main.rs:10]",
            "[[src/main.rs:10 -> main.rs]]",
            0,
        )
    });
}

fn test_dbg_with_argument(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_highlights(
            fixture.db(),
            &filter(fixture),
            "[src/main.rs:3] x = 10",
            "[[src/main.rs:3 -> main.rs]] x = 10",
            0,
        )
    });
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsDbgFilterTest",
        [test_empty_dbg, test_dbg_with_argument]
    );
}
