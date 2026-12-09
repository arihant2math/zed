//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/structure/RsBreadcrumbsInfoProviderTest.kt

use rover_ide::structure::rs_breadcrumbs_info_provider::RsBreadcrumbsInfoProvider;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn do_text_test(ctx: &MethodContext<'_>, code: &str, expected: &str) {
    let expected = expected.replace("$ellipsis", RsBreadcrumbsInfoProvider::ELLIPSIS);
    ctx.call_str("doTextTest", &[code, &expected]);
}

fn test_long_if_expr_truncation(ctx: &MethodContext<'_>) {
    do_text_test(
        ctx,
        "
        fn main() {
            if 1 > 2 && 3 > 4 && 1 > 2 && 3 > 4 {
                /*caret*/
            }
        }
    ",
        "
        main()
        if 1 > 2 && 3 > 4 $ellipsis
    ",
    );
}

fn test_long_match_expr_truncation(ctx: &MethodContext<'_>) {
    do_text_test(
        ctx,
        "
        fn main() {
            match 1 > 2 && 3 > 4 && 1 > 2 && 3 > 4 {
                /*caret*/
            }
        }
    ",
        "
        main()
        match 1 > 2 && 3 > 4 $ellipsis
    ",
    );
}

fn test_long_for_expr_truncation(ctx: &MethodContext<'_>) {
    do_text_test(
        ctx,
        "
        fn main() {
            for _ in 0..000000000000000000002 {
                /*caret*/
            }
        }
    ",
        "
        main()
        for _ in 0..000000000000$ellipsis
    ",
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsBreadcrumbsInfoProviderTest",
        [
            test_long_if_expr_truncation,
            test_long_match_expr_truncation,
            test_long_for_expr_truncation
        ]
    );
}
