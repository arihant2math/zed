//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/filters/RsConsoleFilterTest.kt

use rover_ide::runconfig::filters::RsConsoleFilter;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use super::highlight_filter_test_base::{check_highlights, run};

fn filter(fixture: &TestFixture) -> RsConsoleFilter {
    RsConsoleFilter::new(fixture.project_dir().clone())
}

fn check(ctx: &MethodContext<'_>, before: &str, after: &str, line_index: usize) {
    run(ctx, |fixture| {
        check_highlights(fixture.db(), &filter(fixture), before, after, line_index)
    });
}

fn test_type_error(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "src/main.rs:4:5: 4:12 error: this function takes 0 parameters but 1 parameter was supplied [E0061]",
        "[src/main.rs:4:5 -> main.rs]: 4:12 error: this function takes 0 parameters but 1 parameter was supplied [E0061]",
        0,
    );
}

fn test_offsets_for_several_lines(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "/home/user/.multirust/toolchains/beta/bin/cargo run
   Compiling rustraytracer v0.1.0 (file:///home/user/projects/rustraytracer)
src/main.rs:25:26: 25:40 error: no method named `read_to_string` found for type `core::result::Result<std::fs::File, std::io::error::Error>` in the current scope",
        "[src/main.rs:25:26 -> main.rs]: 25:40 error: no method named `read_to_string` found for type `core::result::Result<std::fs::File, std::io::error::Error>` in the current scope",
        2,
    );
}

fn test_new_error_format(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "error: the trait bound `std::string::String: std::ops::Index<_>` is not satisfied [--explain E0277]
 --> src/main.rs:4:5",
        " --> [src/main.rs:4:5 -> main.rs]",
        1,
    );
}

fn test_new_error_format_more_spaces(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "error: the trait bound `std::string::String: std::ops::Index<_>` is not satisfied [--explain E0277]
   --> src/main.rs:4:5",
        "   --> [src/main.rs:4:5 -> main.rs]",
        1,
    );
}

fn test_new_error_format_new_line(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "error: the trait bound `std::string::String: std::ops::Index<_>` is not satisfied [--explain E0277]
 --> src/main.rs:4:5
",
        " --> [src/main.rs:4:5 -> main.rs]\n",
        1,
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsConsoleFilterTest",
        [
            test_type_error,
            test_offsets_for_several_lines,
            test_new_error_format,
            test_new_error_format_more_spaces,
            test_new_error_format_new_line
        ]
    );
}
