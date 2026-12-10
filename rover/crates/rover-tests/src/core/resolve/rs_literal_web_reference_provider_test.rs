//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/ref/RsLiteralWebReferenceProviderTest.kt

use rover_test_harness::harness::annotation_to_marker;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::markers::{
    HighlightCheck, HighlightMarker, STANDARD_HIGHLIGHT_TAGS, extract_carets, parse_highlighting,
};
use rover_test_harness::util::trim_indent;

const CLASS: &str = "RsLiteralWebReferenceProviderTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkUrlReferences", check_url_references);
}

fn expected_url(arg: &Arg) -> Result<Option<String>, Unsupported> {
    match arg {
        Arg::String { value } => Ok(Some(value.clone())),
        Arg::Literal { value } if value.is_null() => Ok(None),
        other => Err(Unsupported::new(format!(
            "unsupported expected URL {other:?}"
        ))),
    }
}

/// `checkUrlReferences(code, vararg expectedUrls)`: the highlighting of `code` has the `<info>`
/// highlights of its web references, and the web references at the carets have the expected
/// URLs (`null` where there is no web reference).
fn check_url_references(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = trim_indent(ctx.call.string(0)?);
    let expected_urls = ctx.call.positional()[1..]
        .iter()
        .map(|it| expected_url(it))
        .collect::<Result<Vec<_>, _>>()?;
    ctx.base().run(|fixture| {
        let mut expected = None;
        fixture.inline_file_with(&code, "main.rs", |wrapped| {
            expected = Some(parse_highlighting(
                &extract_carets(wrapped).text,
                STANDARD_HIGHLIGHT_TAGS,
            ));
            parse_highlighting(wrapped, STANDARD_HIGHLIGHT_TAGS).text
        });
        let expected = expected.expect("invariant: the transform ran");
        let carets = fixture.all_caret_offsets();
        assert!(
            !carets.is_empty(),
            "You should specify at least one caret position"
        );

        let annotations = expect_hook(fixture.hooks().highlight(
            fixture.db(),
            fixture.file_id(),
            &fixture.highlight_request(),
        ));
        let actual: Vec<HighlightMarker> = annotations.iter().map(annotation_to_marker).collect();
        let check = HighlightCheck {
            check_warnings: false,
            check_infos: true,
            check_weak_warnings: false,
            ignore_extra_highlighting: false,
            extra_tags: Vec::new(),
        };
        check.assert_matches(&expected, &actual);

        let actual_urls: Vec<Option<String>> = carets
            .into_iter()
            .map(|offset| {
                expect_hook(fixture.hooks().web_reference_url_at(
                    fixture.db(),
                    fixture.file_id(),
                    offset,
                ))
            })
            .collect();
        assert_eq!(expected_urls, actual_urls);
    });
    Ok(())
}
