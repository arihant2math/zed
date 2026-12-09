//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/tt/TokenTreeParserTest.kt

use rover_core::macros::proc::ProMacroExpanderVersion;
use rover_core::macros::tt::{FlatTree, TokenTreeParserExt};
use rover_syntax::parser::create_rust_psi_builder;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

fn do_test(code: &str, expected: &str) {
    let subtree = create_rust_psi_builder(code).parse_subtree(0, 0).subtree;
    let version = ProMacroExpanderVersion::EncodeCloseSpanVersion;
    let restored = FlatTree::from_subtree(&subtree, version)
        .to_token_tree(version)
        .unwrap_or_else(|error| panic!("invalid flat tree: {error}"));
    assert_eq!(subtree, restored);
    assert_eq!(trim_indent(expected), subtree.to_debug_string());
}

/// `doTest(code, expected)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    do_test(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("TokenTreeParserTest", "doTest", do_test_driver);
}
