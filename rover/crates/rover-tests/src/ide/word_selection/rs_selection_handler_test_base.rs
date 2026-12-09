//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/wordSelection/RsSelectionHandlerTestBase.kt

use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::perform_editor_action;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::{trim_indent, trim_margin};

const CLASS: &str = "RsSelectionHandlerTestBase";

/// `doTest(before, *after)`: each "Extend Selection" turns the text into the next of `after`,
/// with and without the code wrapped in a macro call.
fn do_test(fixture: &mut TestFixture, before: &str, after: &[String]) {
    do_test_inner(fixture, before, after);
    let wrap = |s: &str| {
        trim_indent(&format!(
            "
           macro_rules! foo {{ ($ i:item) => {{ $ i }} }}
           foo! {{
           {s}
           }}
        "
        ))
    };
    let after: Vec<String> = after.iter().map(|it| wrap(it)).collect();
    do_test_inner(fixture, &wrap(before), &after);
}

fn do_test_inner(fixture: &mut TestFixture, before: &str, after: &[String]) {
    fixture.configure_by_text_named("main.rs", before);
    for text in after {
        perform_editor_action(fixture, "EditorSelectWord");
        fixture.check_result(text);
    }
}

fn run(ctx: &DriverContext<'_>, transform: fn(&str) -> String) -> Result<(), Unsupported> {
    let texts = ctx
        .call
        .positional()
        .into_iter()
        .enumerate()
        .map(|(index, arg)| {
            arg.as_str().map(transform).ok_or_else(|| {
                Unsupported::new(format!(
                    "`{}` needs a string argument #{index}",
                    ctx.call.callee
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let Some((before, after)) = texts.split_first() else {
        return Err(Unsupported::new(format!(
            "`{}` without a text",
            ctx.call.callee
        )));
    };
    ctx.base().run(|fixture| do_test(fixture, before, after));
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", |ctx| run(ctx, str::to_owned));
    runner.register(CLASS, "doTestWithTrimmedMargins", |ctx| {
        run(ctx, trim_margin)
    });
}
