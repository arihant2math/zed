//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/filters/RsBacktraceFilterTest.kt

use rover_ide::runconfig::filters::{Filter, RsBacktraceFilter};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_test_harness::util::{single_project, single_workspace};

use super::highlight_filter_test_base::{
    check_highlights, check_highlights_in_tree, check_no_highlights, run,
};

const FULL_OUTPUT: &str = "    Running `target/debug/test`
thread '<main>' panicked at 'called `Option::unwrap()` on a `None` value', ../src/libcore/option.rs:325
stack backtrace:
   1:     0x7feeefb45b1f - std::sys::backtrace::tracing::imp::write::h3800f45f421043b8
   2:     0x7feeefb47b93 - std::panicking::default_hook::hf3839060ccbb8764
   3:     0x7feeefb4095d - std::panicking::rust_panic_with_hook::h5dd7da6bb3d06020
   4:     0x7feeefb48151 - std::panicking::begin_panic::h9bf160aee246b9f6
   5:     0x7feeefb411fa - std::panicking::begin_panic_fmt::haf08a9a70a097ee1
   6:     0x7feeefb480ee - rust_begin_unwind
   7:     0x7feeefb7d11f - core::panicking::panic_fmt::h93df64e7370b5253
   8:     0x7feeefb7d3f8 - core::panicking::panic::h9d5bd65bbb401959
   9:     0x7feeefb3f765 - <core::option::Option<T>>::unwrap::hbe9ea065746f6376
                        at ../src/libcore/macros.rs:21
  10:     0x7feeefb3f538 - btest::main::h888e623968051ab6
                        at src/main.rs:22";

fn filter(fixture: &TestFixture) -> RsBacktraceFilter {
    let workspace = single_workspace(fixture.cargo_projects().service().as_ref());
    RsBacktraceFilter::new(Some(fixture.project_dir().clone()), Some(workspace))
}

fn check(ctx: &MethodContext<'_>, before: &str, after: &str) {
    run(ctx, |fixture| {
        check_highlights(fixture.db(), &filter(fixture), before, after, 0)
    });
}

fn check_in_tree(ctx: &MethodContext<'_>, code: &str, before: &str, after: &str) {
    run(ctx, |fixture| {
        let filter = filter(fixture);
        check_highlights_in_tree(fixture, &filter, code, before, after, 0)
    });
}

fn check_none(ctx: &MethodContext<'_>, text: &str) {
    run(ctx, |fixture| {
        check_no_highlights(fixture.db(), &filter(fixture), text)
    });
}

fn test_rustc_source_code_link(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "          at src/main.rs:24",
        "          at [src/main.rs:24 -> main.rs]",
    );
}

fn test_rustc_source_code_link_with_absolute_path(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        let abs_path = format!("{}/src/main.rs", fixture.project_dir().as_str());
        check_highlights(
            fixture.db(),
            &filter(fixture),
            &format!("          at {abs_path}:24"),
            &format!("          at [{abs_path}:24 -> main.rs]"),
            0,
        )
    });
}

fn test_full_backtrace_line(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "   7:     0x7feeefb7d11f - std::io::Stdin::read_line::h93df64e7370b5253",
        "   7:     0x7feeefb7d11f - [std::io::Stdin::read_line -> stdio.rs][::h93df64e7370b5253]",
    );
}

fn test_short_backtrace_line(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "   7: std::io::Stdin::read_line",
        "   7: [std::io::Stdin::read_line -> stdio.rs]",
    );
}

fn test_backtrace_no_links_to_internal_calls(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "  16:        0x106bfe616 - std::rt::lang_start::h538f8960e7644c80",
        "  16:        0x106bfe616 - std::rt::lang_start[::h538f8960e7644c80]",
    );
}

fn test_backtrace_line_with_closure(ctx: &MethodContext<'_>) {
    check(
        ctx,
        " 103:     0x7feeefb480ee - std::io::Stdin::lock::{{closure}}::hbe9ea065746f6376",
        " 103:     0x7feeefb480ee - [std::io::Stdin::lock::{{closure}} -> stdio.rs][::hbe9ea065746f6376]",
    );
}

fn test_backtrace_line_with_generics(ctx: &MethodContext<'_>) {
    check(
        ctx,
        "  10:     0x70ae3fe9d6a3 - <core::option::Option<T>>::unwrap::h5dd7da6bb3d06020",
        "  10:     0x70ae3fe9d6a3 - [<core::option::Option<T>>::unwrap -> option.rs][::h5dd7da6bb3d06020]",
    );
}

fn test_backtrace_no_links_to_unknown_functions(ctx: &MethodContext<'_>) {
    check_none(
        ctx,
        "  17:        0x106c24240 - foo::bar::unknown[::h5dd7da6bb3d06020]",
    );
}

fn test_backtrace_not_applied_to_internal_functions(ctx: &MethodContext<'_>) {
    check_none(ctx, "  19:        0x106bf9a49 - main");
}

fn test_full_output(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_highlights(
            fixture.db(),
            &filter(fixture),
            FULL_OUTPUT,
            "                        at [src/main.rs:22 -> main.rs]",
            14,
        )
    });
}

fn test_full_output_without_explicit_project_dir_and_workspace(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        let cargo_project = single_project(fixture.cargo_projects().service().as_ref());
        assert_eq!(
            cargo_project.root_dir().as_ref(),
            Some(fixture.project_dir())
        );
        check_highlights(
            fixture.db(),
            &RsBacktraceFilter::default(),
            FULL_OUTPUT,
            "                        at [src/main.rs:22 -> main.rs]",
            14,
        )
    });
}

fn test_crate_with_a_hyphen_in_name(ctx: &MethodContext<'_>) {
    check_in_tree(
        ctx,
        "
                //- dep-lib/lib.rs
                fn foo() {}/*caret*/
            ",
        "  6: dep_lib::foo",
        "  6: [dep_lib::foo -> lib.rs]",
    );
}

fn test_resolve_stdlib_link(ctx: &MethodContext<'_>) {
    check_in_tree(
        ctx,
        "
                //- lib.rs
                fn foo() {}/*caret*/
            ",
        " at src/libstd/panicking.rs:342",
        " at [src/libstd/panicking.rs:342]",
    );
}

fn test_resolve_long_stdlib_link(ctx: &MethodContext<'_>) {
    check_in_tree(
        ctx,
        "
                //- lib.rs
                fn foo() {}/*caret*/
            ",
        " at /rustc/foo/src/libstd/panicking.rs:342",
        " at [/rustc/foo/src/libstd/panicking.rs:342]",
    );
}

fn test_backtrace_filter_can_be_safely_created_as_extension(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        let filter: Box<dyn Filter> = Box::new(RsBacktraceFilter::default());
        check_no_highlights(
            fixture.db(),
            filter.as_ref(),
            "  19:        0x106bf9a49 - main",
        );
    });
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsBacktraceFilterTest",
        [
            test_rustc_source_code_link,
            test_rustc_source_code_link_with_absolute_path,
            test_full_backtrace_line,
            test_short_backtrace_line,
            test_backtrace_no_links_to_internal_calls,
            test_backtrace_line_with_closure,
            test_backtrace_line_with_generics,
            test_backtrace_no_links_to_unknown_functions,
            test_backtrace_not_applied_to_internal_functions,
            test_full_output,
            test_full_output_without_explicit_project_dir_and_workspace,
            test_crate_with_a_hyphen_in_name,
            test_resolve_stdlib_link,
            test_resolve_long_stdlib_link,
            test_backtrace_filter_can_be_safely_created_as_extension
        ]
    );
}
