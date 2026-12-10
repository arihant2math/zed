//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/lexer/RsRestartLexingTestCase.kt

use rover_test_harness::editor_highlighter::{DocumentChange, EditorHighlighter};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsRestartLexingTestCase",
        "doTestLexerRestart",
        do_test_driver,
    );
}

fn do_test_lexer_restart(fixture: &mut TestFixture, text: &str, c: char) {
    fixture.configure_by_text_named("main.rs", text);
    let mut restarted = EditorHighlighter::new(fixture.editor().text());
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| {
        let before = editor.text().to_owned();
        expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])));
        if let Some(change) = DocumentChange::between(&before, editor.text()) {
            restarted.document_changed(editor.text(), change);
        }
    });
    let text = fixture.editor().text().to_owned();
    assert!(!restarted.segments().is_empty(), "no tokens in `{text}`");

    fixture.configure_by_text_named("copy.rs", &text);
    let full = EditorHighlighter::new(fixture.editor().text());

    for (restarted, full) in restarted.segments().iter().zip(full.segments()) {
        assert_eq!(restarted.token_type, full.token_type);
        assert_eq!(restarted.range.start, full.range.start);
    }
    assert_eq!(
        restarted.segments().len(),
        full.segments().len(),
        "the lexers end together"
    );
}

/// `doTestLexerRestart(text, char)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let text = ctx.call.string(0)?;
    let c = ctx
        .call
        .positional()
        .get(1)
        .and_then(|it| it.as_char())
        .ok_or_else(|| Unsupported::new("`doTestLexerRestart` needs a char argument #1"))?;
    ctx.base()
        .run(|fixture| do_test_lexer_restart(fixture, text, c));
    Ok(())
}
