//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/type/RsScopeTest.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{AnyRsInferenceContextOwner, PsiElement};
use rover_core::types::regions::{ScopeExt, get_region_scope_tree};
use rover_syntax::generated::nodes::RsPatBinding;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use crate::psi_util::find_element_at_offset;

/// Start-of-expected-scope mark.
const START_MARKER: &str = "/*start*/";
/// End-of-expected-scope mark.
const END_MARKER: &str = "/*end*/";

/// `//^` marks pat bindings; the lowest common ancestor of their scopes must span from
/// [`START_MARKER`] to [`END_MARKER`].
fn do_test(ctx: &DriverContext<'_>, code: &str) {
    let scope_start_offset = find_marker(code, START_MARKER);
    let scope_end_offset = find_marker(code, END_MARKER);
    assert!(
        scope_start_offset < scope_end_offset,
        "`{START_MARKER}` occurs before `{END_MARKER}`"
    );
    let expected_span = TextRange::new(
        text_size(scope_start_offset),
        text_size(scope_end_offset - START_MARKER.len()),
    );

    let mut text = code.to_owned();
    text.replace_range(scope_end_offset..scope_end_offset + END_MARKER.len(), "");
    text.replace_range(
        scope_start_offset..scope_start_offset + START_MARKER.len(),
        "",
    );

    ctx.base().run(|fixture| {
        fixture.inline_file(&text, "main.rs");
        let db = fixture.db();

        let scopes = fixture
            .find_markers("^")
            .into_iter()
            .map(|marker| {
                assert!(marker.data.is_empty(), "Did not expect marker data");
                let pat = find_element_at_offset::<RsPatBinding>(fixture, marker.offset);
                let context_owner = pat
                    .ancestor_or_self::<AnyRsInferenceContextOwner>(db)
                    .expect("Cannot find pat owner");
                let scope_tree = get_region_scope_tree(db, &context_owner);
                let scope = scope_tree
                    .get_variable_scope_rs_pat_binding(&pat)
                    .unwrap_or_else(|| {
                        panic!("Cannot infer scope of pat: `{}`", pat.text(db))
                    });
                (scope, scope_tree)
            });
        let (scope, _) = scopes
            .reduce(|(scope1, scope_tree1), (scope2, scope_tree2)| {
                assert!(
                    scope_tree1 == scope_tree2,
                    "Scopes refer to different scope trees"
                );
                let scopes_common_ancestor =
                    scope_tree1.get_lowest_common_ancestor(&scope1, &scope2);
                (scopes_common_ancestor, scope_tree1)
            })
            .expect("No `//^` marker");

        assert_eq!(scope.span(), expected_span);
    });
}

#[track_caller]
fn find_marker(text: &str, marker: &str) -> usize {
    let marker_offset = text
        .find(marker)
        .unwrap_or_else(|| panic!("No `{marker}` marker:\n{text}"));
    assert!(
        !text[marker_offset + 1..].contains(marker),
        "More than one `{marker}` marker:\n{text}"
    );
    marker_offset
}

fn text_size(offset: usize) -> TextSize {
    TextSize::try_from(offset).expect("offset fits in a text size")
}

fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    do_test(ctx, ctx.call.string(0)?);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsScopeTest", "doTest", do_test_driver);
}
