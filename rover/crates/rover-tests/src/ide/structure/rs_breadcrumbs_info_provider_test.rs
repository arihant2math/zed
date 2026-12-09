//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/structure/RsBreadcrumbsInfoProviderTest.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsNode};
use rover_ide::framework::find_element_at;
use rover_ide::structure::rs_breadcrumbs_info_provider::RsBreadcrumbsInfoProvider;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::register_ported;
use rover_test_harness::util::{assert_same_lines, trim_indent};

/// `myFixture.breadcrumbsAtCaret`: the texts of the breadcrumbs of the element at the caret and
/// its ancestors, outermost first.
fn breadcrumbs_at_caret(fixture: &TestFixture) -> Vec<String> {
    let db = fixture.db();
    let Some(token) = db
        .rust_syntax(fixture.file_id())
        .and_then(|root| find_element_at(&root, fixture.caret_offset()))
    else {
        return Vec::new();
    };
    let provider = RsBreadcrumbsInfoProvider;
    let mut crumbs: Vec<String> = token
        .parent_ancestors()
        .map(|node| PsiNode::new(RsNode::from(node)))
        .filter(|element| provider.accept_element(db, element))
        .map(|element| provider.get_element_info(db, &element))
        .collect();
    crumbs.reverse();
    crumbs
}

/// `doTextTest(content, info)`.
fn do_text_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (content, info) = (ctx.call.string(0)?, ctx.call.string(1)?);
    ctx.base().run(|fixture| {
        fixture.inline_main(&trim_indent(content));
        assert_same_lines(
            &trim_indent(info),
            &breadcrumbs_at_caret(fixture).join("\n"),
        );
    });
    Ok(())
}

/// `doWholeFileTextTest(content, info)`: the first breadcrumb of the text of each element of
/// the file, with the caret in front of it.
fn do_whole_file_text_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (content, info) = (ctx.call.string(0)?, ctx.call.string(1)?);
    ctx.base().run(|fixture| {
        fixture.inline_main(content);
        let root = fixture
            .db()
            .rust_syntax(fixture.file_id())
            .expect("main.rs is a Rust file");
        let texts: Vec<String> = root
            .descendants()
            .skip(1)
            .filter(|node| {
                AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node.clone()))).is_some()
            })
            .map(|node| node.text())
            .collect();
        let actual: Vec<String> = texts
            .iter()
            .filter_map(|text| {
                fixture.inline_main(&format!("/*caret*/{text}"));
                breadcrumbs_at_caret(fixture).into_iter().next()
            })
            .collect();
        assert_same_lines(&trim_indent(info), &actual.join("\n"));
    });
    Ok(())
}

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
    runner.register(
        "RsBreadcrumbsInfoProviderTest",
        "doTextTest",
        do_text_test_driver,
    );
    runner.register(
        "RsBreadcrumbsInfoProviderTest",
        "doWholeFileTextTest",
        do_whole_file_text_test_driver,
    );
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
