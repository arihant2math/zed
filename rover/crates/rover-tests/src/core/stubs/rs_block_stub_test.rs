//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/stubs/RsBlockStubTest.kt

use rover_core::resolve2::util::RsBlockStubBuilderExt;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlock, RsFunction};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::golden::stub_tree_to_string;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

fn do_test(fixture: &mut TestFixture, code: &str, expected_stub_text: &str) {
    let file = fixture.inline_file(code, "main.rs");
    let root = fixture
        .db()
        .rust_syntax(file)
        .expect("the inline file is a Rust file");
    let function = root
        .descendants()
        .find_map(RsFunction::cast)
        .expect("a function in the file");
    let block = function
        .syntax()
        .children()
        .find_map(RsBlock::cast)
        .expect("the function has a body");
    let stub = block.build_stub().expect("the block stub");
    let stub_text = stub_tree_to_string(&stub);
    assert_eq!(trim_indent(expected_stub_text) + "\n", stub_text);
}

/// `doTest(code, expectedStubText)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let expected = ctx.call.string(1)?;
    ctx.base().run(|fixture| do_test(fixture, code, expected));
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsBlockStubTest", "doTest", do_test_driver);
}
