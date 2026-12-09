//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/stubs/RsStubTest.kt

use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::golden::stub_tree_to_string;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

fn do_test(fixture: &TestFixture, code: &str, expected_stub_text: &str) {
    let file_name = "main.rs";
    fixture.create_file_tree(&file_tree_from_text(&format!("//- {file_name}\n{code}")));
    let file = fixture
        .find_file_in_temp_dir(file_name)
        .unwrap_or_else(|| panic!("`{file_name}` not found"));
    let stub_tree = fixture
        .db()
        .file_stub(file)
        .unwrap_or_else(|| panic!("Stub tree is null"));
    let stub_text = stub_tree_to_string(&stub_tree);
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
    runner.register("RsStubTest", "doTest", do_test_driver);
}
