//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/implementMembers/RsNameSuggestionsKtTest.kt

use rover_core::psi::rs_file::RsFile;
use rover_ide::refactoring::extraxt_expression_utils::find_candidate_expressions_to_extract;
use rover_ide::refactoring::rs_name_suggestions::RsNameSuggestionsRsExprExt;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::markers::has_caret_marker;

/// `doTest(before, expected)`: the names suggested for the first expression extractable at the
/// caret are exactly `expected`, in order.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let before = call.string(0)?;
    let expected = match call.positional().get(1) {
        Some(Arg::Call { callee, args }) if callee == "emptyList" && args.is_empty() => Vec::new(),
        Some(arg) => arg
            .as_strings()
            .ok_or_else(|| Unsupported::new(format!("unsupported expected names {arg:?}")))?,
        None => return Err(Unsupported::new("`doTest` without expected names")),
    };
    ctx.base().run(|fixture| {
        assert!(
            has_caret_marker(before),
            "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
        );
        fixture.inline_main(before);
        fixture.open_file_in_editor("main.rs");
        let db = fixture.db();
        let editor = fixture.editor();
        let file = RsFile::from_file_id(db, editor.file_id()).expect("main.rs is a Rust file");
        let expr = find_candidate_expressions_to_extract(db, editor, &file)
            .into_iter()
            .next()
            .expect("no expression to extract at the caret");
        let suggested_names = expr.suggested_names(db);
        let actual: Vec<&str> = suggested_names.all.iter().map(String::as_str).collect();
        assert_eq!(actual, expected);
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsNameSuggestionsKtTest", "doTest", do_test);
}
