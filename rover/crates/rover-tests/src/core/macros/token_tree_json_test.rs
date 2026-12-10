//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/tt/TokenTreeJsonTest.kt

use rover_core::macros::proc::ProMacroExpanderVersion;
use rover_core::macros::tt::{FlatTree, TokenTreeParserExt};
use rover_syntax::parser::create_rust_psi_builder;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::{to_test_pretty_json, trim_indent};

fn do_test(code: &str, expected_json: &str) {
    let subtree = create_rust_psi_builder(code).parse_subtree(0, 0).subtree;
    let version = ProMacroExpanderVersion::EncodeCloseSpanVersion;
    let actual_json = to_test_pretty_json(&FlatTree::from_subtree(&subtree, version));
    assert_eq!(trim_indent(expected_json), actual_json);

    let restored = serde_json::from_str::<FlatTree>(&actual_json)
        .unwrap_or_else(|error| panic!("cannot deserialize flat tree: {error}"))
        .to_token_tree(version)
        .unwrap_or_else(|error| panic!("invalid flat tree: {error}"));
    assert_eq!(restored, subtree);
}

/// `doTest(code, expectedJson)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    do_test(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("TokenTreeJsonTest", "doTest", do_test_driver);
}
