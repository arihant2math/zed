//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/filters/RsPanicFilterTest.kt

use rover_ide::runconfig::filters::RsPanicFilter;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use super::highlight_filter_test_base::{check_highlights, run};

fn filter(fixture: &TestFixture) -> RsPanicFilter {
    RsPanicFilter::new(fixture.project_dir().clone())
}

fn test_one_line(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_highlights(
            fixture.db(),
            &filter(fixture),
            "thread 'main' panicked at 'something went wrong', src/main.rs:24",
            "thread 'main' panicked at 'something went wrong', [src/main.rs:24 -> main.rs]",
            0,
        )
    });
}

fn test_one_line_with_line_separator(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_highlights(
            fixture.db(),
            &filter(fixture),
            "thread 'main' panicked at 'something went wrong', src/main.rs:24\n",
            "thread 'main' panicked at 'something went wrong', [src/main.rs:24 -> main.rs]\n",
            0,
        )
    });
}

fn test_full_output(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_highlights(
            fixture.db(),
            &filter(fixture),
            "/Users/user/.cargo/bin/cargo run
   Compiling first_rust v0.1.0 (file:///home/user/projects/panics)
    Finished debug [unoptimized + debuginfo] target(s) in 1.20 secs
     Running `target/debug/panics`
thread 'main' panicked at 'something went wrong', src/main.rs:24",
            "thread 'main' panicked at 'something went wrong', [src/main.rs:24 -> main.rs]",
            4,
        )
    });
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsPanicFilterTest",
        [
            test_one_line,
            test_one_line_with_line_separator,
            test_full_output
        ]
    );
}
