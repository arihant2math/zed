//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsCodeStatusTest.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode};
use rover_core::psi::ext::{CfgUtilsExt, RsCodeStatus};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use crate::engine::resolve::innermost_at;

const CLASS: &str = "RsCodeStatusTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test_driver);
}

/// `doTest(code)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    ctx.base().run(|fixture| do_test(fixture, code));
    Ok(())
}

fn code_status_by_name(name: &str) -> Option<RsCodeStatus> {
    match name {
        "CFG_DISABLED" => Some(RsCodeStatus::CfgDisabled),
        "CFG_UNKNOWN" => Some(RsCodeStatus::CfgUnknown),
        "ATTR_PROC_MACRO_CALL" => Some(RsCodeStatus::AttrProcMacroCall),
        "CODE" => Some(RsCodeStatus::Code),
        _ => None,
    }
}

fn do_test(fixture: &mut TestFixture, code: &str) {
    fixture.inline_main(code);
    let marker = fixture.find_marker("^");
    let element = innermost_at(fixture.db(), fixture.file_id(), marker.offset, |it| {
        AnyRsElement::from_psi_node(it.clone()).is_some()
    })
    .expect("the opened file is a Rust file")
    .and_then(AnyRsElement::from_psi_node)
    .unwrap_or_else(|| panic!("No `RsElement` at the `^` marker"));

    let expected = code_status_by_name(&marker.data)
        .unwrap_or_else(|| panic!("Unknown code status `{}`", marker.data));
    let actual = element.get_code_status(fixture.db(), None);
    assert_eq!(expected, actual);
}
