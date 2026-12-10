//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/proc/RsProcMacroSyntaxFixupTest.kt

use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::{equals_ignore_whitespaces, trim_indent, trim_margin};

const CLASS: &str = "RsProcMacroSyntaxFixupTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkSyntaxFixup", check_syntax_fixup);
}

/// `checkSyntaxFixup(input, expectedOutput)`: `input` under an `#[attr_as_is]` proc macro
/// attribute expands to `expectedOutput` (ignoring whitespace), i.e. the syntax errors of the
/// attributed item are fixed up before it is passed to the macro.
fn check_syntax_fixup(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (input, expected_output) = (ctx.call.string(0)?, ctx.call.string(1)?);
    let code = trim_margin(&format!(
        "
        |use test_proc_macros::attr_as_is;
        |
        |#[attr_as_is]
        |{}
        ",
        trim_indent(input)
    ));
    let expected_output = trim_indent(expected_output);
    ctx.base().run(|fixture| {
        let file = fixture.inline_main(&code);
        let (hooks, db) = (fixture.hooks(), fixture.db());
        let calls = expect_hook(hooks.macro_calls(db, file));
        let [call] = calls.as_slice() else {
            panic!("expected a single macro call, found {}", calls.len());
        };
        let output = expect_hook(hooks.expand_macro_at(db, file, call.start()));
        if !equals_ignore_whitespaces(&expected_output, &output) {
            assert_eq!(expected_output, output);
        }
    });
    Ok(())
}
