//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/fixes/AddTurbofishFixTest.kt

use rover_test_harness::hooks::{HighlightRequest, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported, annotation_base};
use smol_str::SmolStr;

const INTENTION: &str = "Add turbofish operator";

fn wrap_statement(statement: &str) -> String {
    format!(
        "
            fn foo(x: i32) {{
                let _ = {statement};
            }}
        "
    )
}

/// `checkStatement(before, after)`: "Add turbofish operator" turns the statement `before` into
/// `after`, both wrapped into a function body.
fn check_statement(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let before = wrap_statement(ctx.call.string(0)?);
    let after = wrap_statement(ctx.call.string(1)?);
    annotation_base(ctx).check_fix_by_text_without_highlighting(INTENTION, &before, &after);
    Ok(())
}

/// `checkNoIntention(code)`: "Add turbofish operator" is not among the intentions available
/// in the statement `code` wrapped into a function body.
fn check_no_intention(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = wrap_statement(ctx.call.string(0)?);
    ctx.base().run(|fixture| {
        fixture.inline_main(&code);
        let request = HighlightRequest {
            annotators: vec![SmolStr::new("RsErrorAnnotator")],
            ..fixture.highlight_request()
        };
        let hooks = fixture.hooks().clone();
        let available = fixture.with_editor(|db, editor| {
            expect_hook(hooks.available_intentions(db, editor, &request))
        });
        assert!(
            !available.iter().any(|it| it == INTENTION),
            "\"{INTENTION}\" shouldn't be in intentions list"
        );
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "AddTurbofishFixTest",
        "checkNoIntention",
        check_no_intention,
    );
    runner.register("AddTurbofishFixTest", "checkStatement", check_statement);
}
