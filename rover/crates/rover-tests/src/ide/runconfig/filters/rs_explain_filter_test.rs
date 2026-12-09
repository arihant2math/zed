//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/filters/RsExplainFilterTest.kt

use rover_ide::runconfig::filters::{Filter, RsExplainFilter};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn do_test(
    ctx: &MethodContext<'_>,
    line: &str,
    highlighting_start_offset: usize,
    highlighting_end_offset: usize,
) {
    ctx.run(|fixture| {
        let Some(result) = RsExplainFilter.apply_filter(fixture.db(), line, line.len()) else {
            panic!("No match in {line}");
        };
        let [item] = result.result_items.as_slice() else {
            panic!("expected a single item, got {:?}", result.result_items);
        };
        assert_eq!(item.highlight_start_offset, highlighting_start_offset);
        assert_eq!(item.highlight_end_offset, highlighting_end_offset);
        assert!(item.hyperlink_info.is_some());
    });
}

fn test_old_explain_format(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        "src/lib.rs:57:17: 57:25 help: run `rustc --explain E0282` to see a detailed explanation",
        41,
        56,
    );
}

fn test_new_explain_format(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        "error: the trait bound `std::string::String: std::ops::Index<_>` is not satisfied [--explain E0277]",
        83,
        98,
    );
}

fn test_error_format(ctx: &MethodContext<'_>) {
    do_test(ctx, "error[E0382]: use of moved value: `v`", 5, 12);
}

fn test_warning_format(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        "warning[E0122]: trait bounds are not (yet) enforced in type definitions",
        7,
        14,
    );
}

fn test_nothing_to_see(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let text = "src/lib.rs:57:17: 57:25 error: unable to infer enough type information about `_`; type annotations or generic parameter binding required [E0282]";
        assert!(
            RsExplainFilter
                .apply_filter(fixture.db(), text, text.len())
                .is_none()
        );
    });
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsExplainFilterTest",
        [
            test_old_explain_format,
            test_new_explain_format,
            test_error_format,
            test_warning_format,
            test_nothing_to_see
        ]
    );
}
