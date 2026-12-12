//! Run configuration producer and `Cargo.toml` test bases.

use smol_str::SmolStr;

use super::annotation::{HighlightFlags, RsAnnotationTestBase};
use super::completion::RsCompletionTestBase;
use super::resolve::{check_resolved_file, checked_resolve};
use crate::file_tree::{FileTree, file_tree_from_text};
use crate::fixture::{RsTestBase, TestFixture};
use crate::golden::{GoldenDir, dirs};
use crate::hooks::{HighlightRequest, expect_hook};
use crate::markers::{HighlightMarkup, extract_carets, parse_highlighting, replace_caret_marker};
use crate::util::trim_indent;

test_base!(
    /// `RunConfigurationProducerTestBase`: the configurations produced at the caret compared
    /// with `.xml` golden files.
    RunConfigurationProducerTestBase {}
);

impl Default for RunConfigurationProducerTestBase {
    fn default() -> Self {
        RunConfigurationProducerTestBase::new()
    }
}

impl RunConfigurationProducerTestBase {
    pub fn new() -> RunConfigurationProducerTestBase {
        RunConfigurationProducerTestBase {
            base: RsTestBase::new(),
        }
    }

    /// Creates `tree`, opens the file with the caret and compares the produced configurations
    /// with `<test name>.xml`.
    #[track_caller]
    pub fn check_on_element(&self, test_name: &str, tree: &FileTree) {
        let case = GoldenDir::new(dirs::RUN_CONFIGURATION_PRODUCERS).case(test_name);
        self.base.run(|fixture| {
            fixture.create_and_open_file_with_caret_marker(tree);
            let xml = expect_hook(
                fixture
                    .hooks()
                    .run_configurations(fixture.db(), fixture.editor()),
            );
            case.assert_matches("xml", &xml);
        });
    }
}

test_base!(
    /// `CargoTomlTestBase` and its subclasses: `Cargo.toml` completion and highlighting.
    CargoTomlTestBase {
        request: HighlightRequest
    }
);

impl Default for CargoTomlTestBase {
    fn default() -> Self {
        CargoTomlTestBase::new()
    }
}

impl CargoTomlTestBase {
    pub fn new() -> CargoTomlTestBase {
        CargoTomlTestBase {
            base: RsTestBase::new(),
            request: HighlightRequest::default(),
        }
    }

    pub fn with_inspection(inspection: &str) -> CargoTomlTestBase {
        CargoTomlTestBase {
            base: RsTestBase::new(),
            request: HighlightRequest {
                inspections: vec![SmolStr::new(inspection)],
                ..HighlightRequest::default()
            },
        }
    }

    fn completion(&self) -> RsCompletionTestBase {
        RsCompletionTestBase {
            base: self.base.clone(),
            file_name: "Cargo.toml".to_owned(),
        }
    }

    /// `doSingleCompletion(before, after)` in `Cargo.toml`.
    #[track_caller]
    pub fn do_single_completion(&self, before: &str, after: &str) {
        self.completion().do_single_completion(before, after);
    }

    /// `checkContainsCompletion(variants, code)` in `Cargo.toml`.
    #[track_caller]
    pub fn check_contains_completion(&self, variants: &[&str], code: &str) {
        self.completion().check_contains_completion(variants, code);
    }

    #[track_caller]
    pub fn check_no_completion(&self, code: &str) {
        self.completion().check_no_completion(code);
    }

    /// `completionFixture.checkCompletion(lookupString, before, after, completionChar)` in
    /// `Cargo.toml`.
    #[track_caller]
    pub fn check_completion(
        &self,
        lookup_string: &str,
        before: &str,
        after: &str,
        completion_char: char,
    ) {
        self.completion()
            .check_completion(lookup_string, before, after, completion_char);
    }

    /// `doSingleCompletionByFileTree(fileTree, after)` with the caret in a `Cargo.toml`.
    #[track_caller]
    pub fn do_single_completion_by_tree(&self, tree: &FileTree, after: &str) {
        self.completion()
            .do_single_completion_by_tree(tree, after, true);
    }

    /// `checkNotContainsCompletion(variants, code)` in `Cargo.toml`.
    #[track_caller]
    pub fn check_not_contains_completion(&self, variants: &[&str], code: &str) {
        self.completion()
            .check_not_contains_completion(variants, code);
    }

    /// `doFirstCompletion(before, after)` in `Cargo.toml`.
    #[track_caller]
    pub fn do_first_completion(&self, before: &str, after: &str) {
        self.completion().do_first_completion(before, after);
    }

    fn annotation(&self) -> RsAnnotationTestBase {
        RsAnnotationTestBase {
            base: self.base.clone(),
            request: self.request.clone(),
            extra_tags: Vec::new(),
        }
    }

    /// Configures `Cargo.toml` with `text` (markup with highlighting tags) and returns the
    /// expected markup.
    fn configure_highlighting(
        annotation: &RsAnnotationTestBase,
        fixture: &mut TestFixture,
        text: &str,
    ) -> HighlightMarkup {
        let tags = annotation.tags();
        let markup = parse_highlighting(&trim_indent(text), &tags);
        fixture.configure_by_text_named("Cargo.toml", &markup.text);
        parse_highlighting(&extract_carets(&trim_indent(text)).text, &tags)
    }

    /// `checkByText(text)` of a `Cargo.toml` inspection.
    #[track_caller]
    pub fn check_by_text(&self, text: &str, flags: HighlightFlags) {
        let annotation = self.annotation();
        RsAnnotationTestBase::check_warning_flags(text, flags);
        self.base.run(|fixture| {
            let expected = Self::configure_highlighting(&annotation, fixture, text);
            annotation.check_highlighting(fixture, &expected, flags);
        });
    }

    /// `checkFixByText(fixName, before, after)` of a `Cargo.toml` inspection: checks the
    /// highlighting of `before`, applies the fix and compares the result with `after`.
    #[track_caller]
    pub fn check_fix_by_text(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
    ) {
        let annotation = self.annotation();
        RsAnnotationTestBase::check_warning_flags(before, flags);
        self.base.run(|fixture| {
            let expected = Self::configure_highlighting(&annotation, fixture, before);
            annotation.check_highlighting(fixture, &expected, flags);
            RsAnnotationTestBase::apply_fix(fixture, &annotation.request(fixture), fix_name);
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// The reference at `#^` resolves to an element in `expected_file`.
    #[track_caller]
    pub fn check_resolve(&self, code: &str, expected_file: &str) {
        let tree = file_tree_from_text(code);
        self.base.run(|fixture| {
            fixture.create_and_open_file_with_caret_marker(&tree);
            let marker = fixture.find_marker("^");
            let element = checked_resolve(fixture, marker.offset, "");
            if let Err(message) = check_resolved_file(fixture, &element.file, expected_file) {
                panic!("{message}");
            }
        });
    }
}
