//! Quick documentation, documentation link and quick definition test bases.

use rover_ide::docs::with_external_documentation_base_url;

use super::presentation::hide_specific_styles;
use crate::descriptors::ProjectDescriptor;
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{DocLinkContext, expect_hook};
use crate::util::{assert_same_lines, kotlin_lines, trim_indent};

test_base!(
    /// `RsDocumentationProviderTest`: quick documentation and navigation info at the caret.
    RsDocumentationTestBase {}
);

impl Default for RsDocumentationTestBase {
    fn default() -> Self {
        RsDocumentationTestBase::new()
    }
}

impl RsDocumentationTestBase {
    pub fn new() -> RsDocumentationTestBase {
        RsDocumentationTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `findElementAndOffsetInEditor()`: the element is looked up at the `//^` marker.
    #[track_caller]
    fn move_caret_to_marker(fixture: &mut TestFixture) {
        let offset = fixture.find_marker("^").offset;
        fixture.editor_mut().move_caret_to_offset(offset);
    }

    /// `doTest(code, expected)` of quick documentation: `None` expects no documentation.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected: Option<&str>) {
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .documentation(fixture.db(), fixture.editor()),
            );
            assert_eq!(
                actual.map(|it| it.trim().to_owned()),
                expected.map(|it| trim_indent(it).trim().to_owned())
            );
        });
    }

    /// `doTestRegex(code, expected)` of quick documentation: the trimmed documentation matches
    /// the multiline, dot-matches-all regex `expected` entirely.
    #[track_caller]
    pub fn do_test_regex(&self, code: &str, expected: &str) {
        let expected = regex::Regex::new(&format!(r"\A(?ms:{})\z", trim_indent(expected)))
            .unwrap_or_else(|error| panic!("invalid regex `{expected}`: {error}"));
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .documentation(fixture.db(), fixture.editor()),
            )
            .expect("Expected not null result");
            let actual = actual.trim();
            assert!(
                expected.is_match(actual),
                "`{actual}` doesn't match `{expected}`"
            );
        });
    }

    /// `RsCodeHighlightingInQuickDocumentationTest.doTest(code, expected)`: the quick
    /// documentation of the element at `//^` with inline styles hidden.
    #[track_caller]
    pub fn do_highlighted_test(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .documentation(fixture.db(), fixture.editor()),
            )
            .expect("Expected not null result");
            let actual = hide_specific_styles(&actual);
            assert_same_lines(&trim_indent(expected), actual.trim());
        });
    }

    /// `RsRenderedDocumentationTest.doTest(code, expected)`: the rendered doc comments of the
    /// element at `//^`, with inline styles hidden. `None` expects no rendered documentation.
    #[track_caller]
    pub fn do_rendered_test(&self, code: &str, expected: Option<&str>) {
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .rendered_documentation(fixture.db(), fixture.editor()),
            )
            .map(|it| hide_specific_styles(&it).trim().to_owned());
            match (expected, actual) {
                (None, actual) => {
                    assert!(actual.is_none(), "Expected null, got `{}`", actual.unwrap())
                }
                (Some(_), None) => panic!("Expected not null result"),
                (Some(expected), Some(actual)) => {
                    assert_same_lines(&trim_indent(expected), &actual)
                }
            }
        });
    }

    /// `doUrlTestByText(text, expectedUrl)`: the external documentation URLs of the element at
    /// `//^` are exactly `expected_url`, or none for `None`.
    #[track_caller]
    pub fn do_url_test_by_text(&self, text: &str, expected_url: Option<&str>) {
        self.do_url_test(expected_url, |fixture| {
            fixture.configure_by_text(text);
        });
    }

    /// `doUrlTestByFileTree(text, expectedUrl)`.
    #[track_caller]
    pub fn do_url_test_by_file_tree(&self, text: &str, expected_url: Option<&str>) {
        self.do_url_test(expected_url, |fixture| {
            fixture.configure_by_file_tree(text);
        });
    }

    /// `RsExternalDocUrlTest.doCustomUrlTestByFileTree(text, docBaseUrl, expectedUrl)`:
    /// `doUrlTestByFileTree` with `doc_base_url` as the external documentation base URL.
    #[track_caller]
    pub fn do_custom_url_test_by_file_tree(
        &self,
        text: &str,
        doc_base_url: &str,
        expected_url: &str,
    ) {
        with_external_documentation_base_url(doc_base_url, || {
            self.do_url_test_by_file_tree(text, Some(expected_url));
        });
    }

    #[track_caller]
    fn do_url_test(&self, expected_url: Option<&str>, configure: impl Fn(&mut TestFixture)) {
        self.base.run(|fixture| {
            configure(fixture);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .documentation_urls(fixture.db(), fixture.editor()),
            );
            let expected: Vec<String> = expected_url.into_iter().map(str::to_owned).collect();
            assert_eq!(actual, expected);
        });
    }

    /// `RsQuickNavigationInfoTest.doTest(code, expected)`.
    #[track_caller]
    pub fn do_quick_navigation_test(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .quick_navigation_info(fixture.db(), fixture.editor()),
            );
            assert_eq!(
                actual.as_deref().map(str::trim),
                Some(trim_indent(expected).trim())
            );
        });
    }
}

test_base!(
    /// `RsResolveLinkTest`: documentation links resolved in the context of a named element.
    RsResolveLinkTestBase {}
);

impl Default for RsResolveLinkTestBase {
    fn default() -> Self {
        RsResolveLinkTestBase::new()
    }
}

impl RsResolveLinkTestBase {
    pub fn new() -> RsResolveLinkTestBase {
        RsResolveLinkTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, link)`: `link`, resolved in the context of the named element at `//^`,
    /// refers to the named element at `//X`.
    #[track_caller]
    pub fn do_test(&self, code: &str, link: &str) {
        self.base.run(|fixture| {
            fixture.inline_file(code, "lib.rs");
            let follow_macro_expansions = fixture.config().follow_macro_expansions;
            let named_element_at = |marker: &str| {
                let marker = fixture.find_marker(marker);
                assert!(marker.data.is_empty(), "Did not expect marker data");
                let element = expect_hook(fixture.hooks().named_element_at(
                    fixture.db(),
                    fixture.file_id(),
                    marker.offset,
                    follow_macro_expansions,
                ));
                (marker.offset, element)
            };
            let (context_offset, context) = named_element_at("^");
            assert!(context.is_some(), "No named element at the `//^` marker");
            let (_, expected) = named_element_at("X");
            let expected = expected.expect("No named element at the `//X` marker");
            let actual = expect_hook(fixture.hooks().documentation_element_for_link(
                fixture.db(),
                fixture.file_id(),
                context_offset,
                link,
                follow_macro_expansions,
            ));
            assert_eq!(actual, Some(expected));
        });
    }
}

test_base!(
    /// `RsStdlibResolveLinkTest`: documentation links resolved to files of the standard library.
    RsStdlibResolveLinkTestBase {}
);

impl Default for RsStdlibResolveLinkTestBase {
    fn default() -> Self {
        RsStdlibResolveLinkTestBase::new()
    }
}

impl RsStdlibResolveLinkTestBase {
    /// The code of tests that don't need a particular context: links are resolved in the
    /// context of `Foo`.
    pub const DEFAULT_TEXT: &'static str = "
            struct Foo;
                  //^
        ";

    pub fn new() -> RsStdlibResolveLinkTestBase {
        RsStdlibResolveLinkTestBase {
            base: RsTestBase::new().descriptor(ProjectDescriptor::WithStdlib),
        }
    }

    /// `doTest(link, expectedPaths, code, psiClass)`: `link`, resolved in the context of the
    /// `context` element at `//^`, refers to an element of a file whose path ends with one of
    /// the `|`-separated `...suffix` paths of `expected_paths`.
    #[track_caller]
    pub fn do_test(&self, link: &str, expected_paths: &str, code: &str, context: DocLinkContext) {
        let paths: Vec<&str> = expected_paths.split('|').collect();
        let suffixes: Vec<&str> = paths
            .iter()
            .map(|path| {
                path.strip_prefix("...").unwrap_or_else(|| {
                    panic!("Expected path should start with '...', but '{path}' was found")
                })
            })
            .collect();
        self.base.run(|fixture| {
            fixture.inline_file(code, "main.rs");
            let marker = fixture.find_marker("^");
            assert!(marker.data.is_empty(), "Did not expect marker data");
            let actual = expect_hook(fixture.hooks().documentation_link_target_file(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
                context,
                link,
                fixture.config().follow_macro_expansions,
            ))
            .unwrap_or_else(|| panic!("Failed to resolve link {link}"));
            if !suffixes.iter().any(|it| actual.as_str().ends_with(it)) {
                match paths.as_slice() {
                    [path] => panic!("Should resolve to {path}, was {actual} instead"),
                    _ => panic!(
                        "Should resolve to one of [{}], was {actual} instead",
                        paths.join(", ")
                    ),
                }
            }
        });
    }
}

test_base!(
    /// `RsQuickDefinitionTest`: the definition shown by `ShowImplementationsAction` at the
    /// caret.
    RsQuickDefinitionTestBase {}
);

impl Default for RsQuickDefinitionTestBase {
    fn default() -> Self {
        RsQuickDefinitionTestBase::new()
    }
}

impl RsQuickDefinitionTestBase {
    pub fn new() -> RsQuickDefinitionTestBase {
        RsQuickDefinitionTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, expectedRaw)`: the text of the first element of the implementation view
    /// is `expectedRaw` without its leading and trailing blank lines.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected_raw: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .implementation_view_text(fixture.db(), fixture.editor()),
            )
            .expect("The implementation view shows no elements");
            let lines = kotlin_lines(expected_raw);
            let is_blank = |line: &&str| line.trim().is_empty();
            let first = lines
                .iter()
                .position(|it| !is_blank(it))
                .unwrap_or(lines.len());
            let last = lines
                .iter()
                .rposition(|it| !is_blank(it))
                .map_or(first, |it| it + 1);
            let expected = lines[first..last].join("\n");
            assert_eq!(expected, actual);
        });
    }
}
