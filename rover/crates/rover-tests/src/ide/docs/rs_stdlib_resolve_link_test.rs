//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/docs/RsStdlibResolveLinkTest.kt

use rover_test_harness::json_runner::{Arg, CorpusRunner, MethodContext};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "RsStdlibResolveLinkTest",
        "test fqn link in keyword doc",
        test_fqn_link_in_keyword_doc,
    );
}

/// `doTest(link, expectedPath, code, PsiElement::class.java)`: the context element at the
/// marker is any element, here the `async` keyword.
fn test_fqn_link_in_keyword_doc(ctx: &MethodContext<'_>) {
    ctx.call(
        "doTest",
        vec![
            Arg::string("std/future/trait.Future.html"),
            Arg::string("...core/src/future/future.rs"),
            Arg::string(
                "
        async fn foo() {}
        //^
    ",
            ),
            Arg::Code {
                text: "PsiElement::class.java".to_owned(),
            },
        ],
    );
}
