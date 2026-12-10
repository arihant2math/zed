//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsIsUnderCfgTestTest.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode};
use rover_core::psi::ext::cfg_utils::CfgUtilsExt;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use crate::engine::resolve::innermost_at;

const CLASS: &str = "RsIsUnderCfgTestTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test_driver);
    runner.register(CLASS, "doTestByTree", do_test_by_tree_driver);
}

/// `doTest(code)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    ctx.base().run(|fixture| {
        fixture.inline_main(code);
        do_test(fixture);
    });
    Ok(())
}

/// `doTestByTree(code)`.
fn do_test_by_tree_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    ctx.base().run(|fixture| {
        fixture.create_and_open_file_with_caret_marker(&file_tree_from_text(code));
        do_test(fixture);
    });
    Ok(())
}

#[track_caller]
fn do_test(fixture: &TestFixture) {
    let marker = fixture.find_marker("^");
    let element = innermost_at(fixture.db(), fixture.file_id(), marker.offset, |it| {
        AnyRsElement::from_psi_node(it.clone()).is_some()
    })
    .expect("the opened file is a Rust file")
    .and_then(AnyRsElement::from_psi_node)
    .expect("No `RsElement` at the marker");

    let expected = match marker.data.as_str() {
        "true" => true,
        "false" => false,
        data => panic!("Unknown value `{data}`"),
    };
    let actual = element.is_under_cfg_test(fixture.db());
    assert_eq!(expected, actual);
}
