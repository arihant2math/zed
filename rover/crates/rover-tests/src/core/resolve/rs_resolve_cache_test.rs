//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsResolveCacheTest.kt

use rover_base::text::TextSize;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::{ResolveOutcome, ResolvedElement, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "RsResolveCacheTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkResolvedToXY", check_resolved_to_xy_driver);
    runner.register(
        CLASS,
        "checkResolvedAndThenUnresolved",
        check_resolved_and_then_unresolved_driver,
    );
}

/// `checkResolvedToXY(code, textToType)`.
fn check_resolved_to_xy_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let text_to_type = ctx.call.string(1)?;
    ctx.base().run(|fixture| {
        let offset = configure(fixture, code);
        check_resolved_to(fixture, "X", offset);
        let offset = type_and_commit(fixture, text_to_type, offset);
        check_resolved_to(fixture, "Y", offset);
    });
    Ok(())
}

/// `checkResolvedAndThenUnresolved(code, textToType)`.
fn check_resolved_and_then_unresolved_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let text_to_type = ctx.call.string(1)?;
    ctx.base().run(|fixture| {
        let offset = configure(fixture, code);
        check_resolved_to(fixture, "X", offset);
        let offset = type_and_commit(fixture, text_to_type, offset);
        match resolve_at(fixture, offset) {
            ResolveOutcome::Unresolved | ResolveOutcome::Ambiguous(_) => {}
            ResolveOutcome::NoReference => panic!("element doesn't have reference"),
            ResolveOutcome::Resolved(element) => panic!(
                "reference should be unresolved, was resolved to {} instead",
                element.text
            ),
        }
    });
    Ok(())
}

/// `InlineFile(code).withCaret()`; returns the offset of the `//^` marker.
#[track_caller]
fn configure(fixture: &mut TestFixture, code: &str) -> TextSize {
    fixture.inline_main(code);
    assert!(
        code.contains("/*caret*/") || code.contains("<caret>"),
        "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
    );
    fixture.find_marker("^").offset
}

/// `myFixture.type(text)` and `commitAllDocuments()`. Returns `offset` moved along with the
/// text after the caret, so that it stays in the reference element it was in.
fn type_and_commit(fixture: &mut TestFixture, text: &str, offset: TextSize) -> TextSize {
    let caret = fixture.caret_offset();
    let old_len = TextSize::of(fixture.editor().text());
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, text)));
    fixture.commit_editor();
    let new_len = TextSize::of(fixture.editor().text());
    if offset < caret {
        offset
    } else {
        offset + new_len - old_len
    }
}

#[track_caller]
fn resolve_at(fixture: &TestFixture, offset: TextSize) -> ResolveOutcome {
    expect_hook(fixture.hooks().resolve_at(
        fixture.db(),
        fixture.file_id(),
        offset,
        fixture.config().follow_macro_expansions,
    ))
}

/// `checkedResolve(offset)`.
#[track_caller]
fn checked_resolve(fixture: &TestFixture, offset: TextSize) -> ResolvedElement {
    match resolve_at(fixture, offset) {
        ResolveOutcome::Resolved(element) => element,
        ResolveOutcome::NoReference => panic!("element doesn't have reference"),
        ResolveOutcome::Unresolved => panic!("Failed to resolve the reference"),
        ResolveOutcome::Ambiguous(variants) => panic!(
            "Failed to resolve the reference, multiple variants:\n{}",
            variants
                .iter()
                .map(|it| it.text.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `RsReferenceElement.checkResolvedTo(marker, offset)`: the reference at `offset` resolves to
/// the named element at the `marker` marker.
#[track_caller]
fn check_resolved_to(fixture: &TestFixture, marker: &str, offset: TextSize) {
    let resolved = checked_resolve(fixture, offset);
    let target_offset = fixture.find_marker(marker).offset;
    let target = expect_hook(fixture.hooks().named_element_at(
        fixture.db(),
        fixture.file_id(),
        target_offset,
        fixture.config().follow_macro_expansions,
    ))
    .unwrap_or_else(|| panic!("No named element at the `//{marker}` marker"));
    assert!(
        resolved.key == Some(target),
        "reference should resolve to {target:?} (`//{marker}`), was {resolved:?} instead"
    );
}
