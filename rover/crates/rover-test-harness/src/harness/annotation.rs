//! Annotator and inspection test bases: highlighting markup and quick fixes.

use rover_base::colors::RsColor;
use rover_base::text::TextRange;
use rover_ide::framework::{Annotation, HighlightSeverity};
use smol_str::SmolStr;

use super::auto_import::check_available_in_selections_only;
use crate::file_tree::{TestProject, file_tree_from_text};
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{HighlightRequest, HookError, InspectionOption, expect_hook};
use crate::markers::{
    HighlightCheck, HighlightMarker, HighlightMarkup, INJECT_MARKER, extract_carets,
    parse_highlighting, replace_caret_marker, replace_highlighting_comments_with_xml_tags,
    replace_highlighting_xml_tags_with_rust_comments,
};
use crate::test_wrapping::TestWrapping;
use crate::util::trim_indent;

/// Whether an error of `annotations` hides the less severe highlight of `range`,
/// `UpdateHighlightersUtil.isWarningCoveredByError`: the error contains the range and precedes it
/// in the order of `BY_ACTUAL_START_OFFSET_NO_DUPS`.
fn is_covered_by_error(annotations: &[Annotation], range: TextRange) -> bool {
    annotations.iter().any(|it| {
        it.severity == HighlightSeverity::Error
            && it.range.contains_range(range)
            && (it.range.start() < range.start() || it.range.end() <= range.end())
    })
}

/// The highlight tag of an annotation: the color name for semantic highlighting, else the
/// severity marker.
pub fn annotation_to_marker(annotation: &Annotation) -> HighlightMarker {
    let tag = match (annotation.severity, annotation.text_attributes) {
        (HighlightSeverity::Information | HighlightSeverity::TextAttributes, Some(color)) => {
            color.name()
        }
        (HighlightSeverity::Error, _) if annotation.after_end_of_line => {
            crate::markers::END_LINE_HIGHLIGHT_MARKER
        }
        (HighlightSeverity::Warning, _) if annotation.after_end_of_line => {
            crate::markers::END_LINE_WARNING_MARKER
        }
        (HighlightSeverity::Error, _) => crate::markers::ERROR_MARKER,
        (HighlightSeverity::Warning, _) => crate::markers::WARNING_MARKER,
        (HighlightSeverity::WeakWarning, _) => crate::markers::WEAK_WARNING_MARKER,
        (HighlightSeverity::Information | HighlightSeverity::TextAttributes, None) => {
            crate::markers::INFO_MARKER
        }
    };
    HighlightMarker::new(tag, annotation.range, annotation.message.clone())
}

test_base!(
    /// `RsAnnotationTestBase` with `RsAnnotationTestFixture`: the base of
    /// [`RsAnnotatorTestBase`] and [`RsInspectionsTestBase`].
    RsAnnotationTestBase { request: HighlightRequest, extra_tags: Vec<SmolStr> }
);

/// `RsAnnotatorTestBase(annotatorClass)`.
pub type RsAnnotatorTestBase = RsAnnotationTestBase;

/// `RsInspectionsTestBase(inspectionClass)`.
pub type RsInspectionsTestBase = RsAnnotationTestBase;

/// The flags of `checkByText`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightFlags {
    pub check_warn: bool,
    pub check_info: bool,
    pub check_weak_warn: bool,
    pub ignore_extra_highlighting: bool,
}

impl Default for HighlightFlags {
    fn default() -> HighlightFlags {
        HighlightFlags {
            check_warn: true,
            check_info: false,
            check_weak_warn: false,
            ignore_extra_highlighting: false,
        }
    }
}

impl HighlightFlags {
    pub const ERRORS: HighlightFlags = HighlightFlags {
        check_warn: false,
        check_info: false,
        check_weak_warn: false,
        ignore_extra_highlighting: false,
    };
    pub const WARNINGS: HighlightFlags = HighlightFlags {
        check_warn: true,
        check_info: false,
        check_weak_warn: true,
        ignore_extra_highlighting: false,
    };
    pub const INFO: HighlightFlags = HighlightFlags {
        check_warn: false,
        check_info: true,
        check_weak_warn: false,
        ignore_extra_highlighting: false,
    };
}

impl RsAnnotationTestBase {
    pub fn with_annotators(annotators: &[&str]) -> RsAnnotationTestBase {
        RsAnnotationTestBase {
            base: RsTestBase::new().test_wrapping(TestWrapping::None),
            request: HighlightRequest {
                annotators: annotators.iter().map(SmolStr::new).collect(),
                ..HighlightRequest::default()
            },
            extra_tags: Vec::new(),
        }
    }

    pub fn with_inspection(inspection: &str) -> RsAnnotationTestBase {
        RsAnnotationTestBase {
            base: RsTestBase::new(),
            request: HighlightRequest {
                inspections: vec![SmolStr::new(inspection)],
                ..HighlightRequest::default()
            },
            extra_tags: Vec::new(),
        }
    }

    /// Sets the option `name` of `inspection`, e.g. `inspection.ignoreWithoutQuickFix = false`.
    pub fn inspection_option(
        mut self,
        inspection: &str,
        name: &str,
        value: serde_json::Value,
    ) -> RsAnnotationTestBase {
        self.request.inspection_options.push(InspectionOption {
            inspection: SmolStr::new(inspection),
            name: SmolStr::new(name),
            value,
        });
        self
    }

    /// `registerSeverities(RsColor.values().map { it.testSeverity })`.
    pub fn register_color_severities(mut self) -> RsAnnotationTestBase {
        self.extra_tags = RsColor::ALL
            .iter()
            .map(|it| SmolStr::new(it.name()))
            .collect();
        self
    }

    pub(super) fn tags(&self) -> Vec<&str> {
        crate::markers::STANDARD_HIGHLIGHT_TAGS
            .iter()
            .copied()
            .chain(self.extra_tags.iter().map(SmolStr::as_str))
            .collect()
    }

    pub(super) fn request(&self, fixture: &TestFixture) -> HighlightRequest {
        let mut request = self.request.clone();
        let config = fixture.highlight_request();
        request.inspections.extend(config.inspections);
        request.batch_mode |= config.batch_mode;
        request
    }

    #[track_caller]
    pub(super) fn check_warning_flags(content: &str, flags: HighlightFlags) {
        if content.contains("</warning>") || content.contains("/*warning**/") {
            assert!(flags.check_warn, "Use `checkWarn = true`");
        }
        if content.contains("</weak_warning>") || content.contains("/*weak_warning**/") {
            assert!(flags.check_weak_warn, "Use `checkWeakWarn = true`");
        }
    }

    /// Configures `text` (markup with highlighting tags) and returns the expected markup.
    #[track_caller]
    pub(super) fn configure(&self, fixture: &mut TestFixture, text: &str) -> HighlightMarkup {
        let tags = self.tags();
        let text = trim_indent(text);
        let source = if fixture.config().test_wrapping == TestWrapping::None {
            text
        } else {
            replace_highlighting_xml_tags_with_rust_comments(&text, &tags)
        };
        let mut expected = None;
        fixture.inline_file_with(&source, "main.rs", |wrapped| {
            let xml = replace_highlighting_comments_with_xml_tags(wrapped, &tags);
            expected = Some(parse_highlighting(&extract_carets(&xml).text, &tags));
            parse_highlighting(&xml, &tags).text
        });
        expected.expect("invariant: the transform ran")
    }

    #[track_caller]
    pub(super) fn check_highlighting(
        &self,
        fixture: &TestFixture,
        expected: &HighlightMarkup,
        flags: HighlightFlags,
    ) {
        let annotations = expect_hook(fixture.hooks().highlight(
            fixture.db(),
            fixture.file_id(),
            &self.request(fixture),
        ));
        let injected = match fixture
            .hooks()
            .injected_fragments(fixture.db(), fixture.file_id())
        {
            Err(HookError::Unwired(_)) => Vec::new(),
            result => expect_hook(result),
        };
        let actual: Vec<HighlightMarker> = annotations
            .iter()
            .map(annotation_to_marker)
            .chain(
                injected
                    .into_iter()
                    .filter(|range| !is_covered_by_error(&annotations, *range))
                    .map(|range| HighlightMarker::new(INJECT_MARKER, range, None)),
            )
            .collect();
        let check = HighlightCheck {
            check_warnings: flags.check_warn,
            check_infos: flags.check_info,
            check_weak_warnings: flags.check_weak_warn,
            ignore_extra_highlighting: flags.ignore_extra_highlighting,
            extra_tags: self.extra_tags.clone(),
        };
        check.assert_matches(expected, &actual);
    }

    /// `checkByText(text, checkWarn, checkInfo, checkWeakWarn, ignoreExtraHighlighting)`.
    #[track_caller]
    pub fn check_by_text_with(&self, text: &str, flags: HighlightFlags) {
        Self::check_warning_flags(text, flags);
        self.base.run(|fixture| {
            let expected = self.configure(fixture, text);
            self.check_highlighting(fixture, &expected, flags);
        });
    }

    /// `RsReferenceImporterTest.doTest(before, after, enabled)`: with
    /// `addUnambiguousImportsOnTheFly = enabled`, highlights `before` twice allowing
    /// modifications and checks that the text became `after`.
    #[track_caller]
    pub fn check_unambiguous_imports_on_the_fly(&self, before: &str, after: &str, enabled: bool) {
        self.base.run(|fixture| {
            fixture
                .code_insight_settings()
                .write()
                .add_unambiguous_imports_on_the_fly = enabled;
            fixture.configure_by_text(before);
            let request = self.request(fixture);
            let hooks = fixture.hooks().clone();
            for _ in 0..2 {
                fixture.with_editor(|db, editor| {
                    expect_hook(hooks.highlight_allowing_modifications(db, editor, &request))
                });
            }
            fixture.unwrap_test_wrapping();
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// `checkByCodeFragment(context, fragment, fragmentConstructor, checkWarn, checkInfo,
    /// checkWeakWarn)`: the highlighting markup of a code fragment made by `constructor` in the
    /// context of the element at the caret of `context`.
    #[track_caller]
    pub fn check_by_code_fragment(
        &self,
        context: &str,
        fragment: &str,
        constructor: &str,
        flags: HighlightFlags,
    ) {
        let tags = self.tags();
        self.base.run(|fixture| {
            fixture.inline_main(&trim_indent(context));
            let expected = parse_highlighting(fragment, &tags);
            let annotations = expect_hook(fixture.hooks().highlight_code_fragment(
                fixture.db(),
                fixture.file_id(),
                fixture.caret_offset(),
                constructor,
                &expected.text,
                &self.request(fixture),
            ));
            let actual: Vec<HighlightMarker> =
                annotations.iter().map(annotation_to_marker).collect();
            let check = HighlightCheck {
                check_warnings: flags.check_warn,
                check_infos: flags.check_info,
                check_weak_warnings: flags.check_weak_warn,
                ignore_extra_highlighting: flags.ignore_extra_highlighting,
                extra_tags: self.extra_tags.clone(),
            };
            check.assert_matches(&expected, &actual);
        });
    }

    #[track_caller]
    pub fn check_by_text(&self, text: &str) {
        self.check_by_text_with(text, HighlightFlags::default());
    }

    #[track_caller]
    pub fn check_errors(&self, text: &str) {
        self.check_by_text_with(text, HighlightFlags::ERRORS);
    }

    #[track_caller]
    pub fn check_warnings(&self, text: &str) {
        self.check_by_text_with(text, HighlightFlags::WARNINGS);
    }

    #[track_caller]
    pub fn check_info(&self, text: &str) {
        self.check_by_text_with(text, HighlightFlags::INFO);
    }

    /// `checkByFileTree(text)`: highlighting of the file with the caret in a multi-file
    /// project, by default loading no other syntax tree (`stubOnly`).
    #[track_caller]
    pub fn check_by_file_tree(&self, text: &str, flags: HighlightFlags, stub_only: bool) {
        Self::check_warning_flags(text, flags);
        let tags = self.tags();
        let xml = replace_highlighting_comments_with_xml_tags(text, &tags);
        self.base.run(|fixture| {
            let project = fixture.configure_by_file_tree(&xml);
            if stub_only {
                let caret_file = project.file_with_caret().to_owned();
                fixture.check_ast_not_loaded(move |path| {
                    !path.as_str().ends_with(&caret_file) && !path.is_macro()
                });
            }
            let markup = parse_highlighting(&fixture.file_text(), &tags);
            let file_id = fixture.file_id();
            fixture.allow_ast_loading();
            let relative = fixture
                .file_path()
                .relative_to(fixture.project_dir())
                .expect("invariant: the open file is in the project");
            fixture.write_file(&relative, &markup.text);
            fixture.configure_from_temp_project_file(&relative);
            debug_assert_eq!(file_id, fixture.file_id());
            self.check_highlighting(fixture, &markup, flags);
        });
    }

    /// `checkDontTouchAstInOtherFiles(text, checkInfo, filePath)`: highlighting of `file_path`
    /// (`main.rs` by default) in the project of `text` must not load the syntax tree of any other
    /// file. Warnings are not checked.
    #[track_caller]
    pub fn check_dont_touch_ast_in_other_files(
        &self,
        text: &str,
        check_info: bool,
        file_path: Option<&str>,
    ) {
        let tags = self.tags();
        let file_path = file_path.unwrap_or("main.rs").to_owned();
        self.base.run(|fixture| {
            fixture.create_file_tree(&file_tree_from_text(text));
            fixture.configure_from_temp_project_file(&file_path);
            let markup = parse_highlighting(&fixture.file_text(), &tags);
            fixture.write_file(&file_path, &markup.text);
            let test_file = file_path.clone();
            fixture.check_ast_not_loaded(move |path| !path.as_str().ends_with(&test_file));
            fixture.configure_from_temp_project_file(&file_path);
            let flags = HighlightFlags {
                check_warn: false,
                check_info,
                check_weak_warn: false,
                ignore_extra_highlighting: false,
            };
            self.check_highlighting(fixture, &markup, flags);
        });
    }

    /// `configureByFileTree(text)`: creates the project of `text` and opens the file with the
    /// caret. Returns the project and the highlighting markup of the opened file, stripped from
    /// the file if `strip_markup`.
    #[track_caller]
    fn configure_by_file_tree_with_markup(
        &self,
        fixture: &mut TestFixture,
        text: &str,
        strip_markup: bool,
    ) -> (TestProject, HighlightMarkup) {
        let tags = self.tags();
        let xml = replace_highlighting_comments_with_xml_tags(text, &tags);
        let project = fixture.configure_by_file_tree(&xml);
        let markup = parse_highlighting(&fixture.file_text(), &tags);
        if strip_markup {
            let relative = fixture
                .file_path()
                .relative_to(fixture.project_dir())
                .expect("invariant: the open file is in the project");
            let with_carets = fixture.editor_text_with_carets(true, true);
            fixture.write_file(&relative, &parse_highlighting(&with_carets, &tags).text);
            fixture.configure_from_temp_project_file(&relative);
        }
        (project, markup)
    }

    /// `checkFixByFileTree(fixName, before, after, checkWarn, checkInfo, checkWeakWarn,
    /// stubOnly)`: with `stub_only`, highlighting must not access the syntax tree of files
    /// other than the one with the caret and macro expansions.
    #[track_caller]
    pub fn check_fix_by_file_tree(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
        stub_only: bool,
    ) {
        self.base.run(|fixture| {
            self.fix_by_file_tree(fixture, fix_name, before, after, flags, stub_only)
        });
    }

    /// The body of [`RsAnnotationTestBase::check_fix_by_file_tree`] in `fixture`.
    #[track_caller]
    pub fn fix_by_file_tree(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
        stub_only: bool,
    ) {
        Self::check_warning_flags(before, flags);
        let (project, expected) = self.configure_by_file_tree_with_markup(fixture, before, true);
        if stub_only {
            let caret_file = project.file_with_caret().to_owned();
            fixture.check_ast_not_loaded(move |path| {
                !path.as_str().ends_with(&caret_file) && !path.is_macro()
            });
        }
        self.check_highlighting(fixture, &expected, flags);
        fixture.allow_ast_loading();
        Self::apply_fix(fixture, &self.request(fixture), fix_name);
        fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
    }

    /// `checkFixByFileTreeWithoutHighlighting(fixName, before, after)`.
    #[track_caller]
    pub fn check_fix_by_file_tree_without_highlighting(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
    ) {
        self.base.run(|fixture| {
            self.fix_by_file_tree_without_highlighting(fixture, fix_name, before, after)
        });
    }

    #[track_caller]
    pub(super) fn fix_by_file_tree_without_highlighting(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        before: &str,
        after: &str,
    ) {
        self.configure_by_file_tree_with_markup(fixture, before, false);
        Self::apply_fix(fixture, &self.request(fixture), fix_name);
        fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
    }

    /// `checkFixAvailableInSelectionOnly(fixName, before, checkWarn, checkInfo,
    /// checkWeakWarn)`: the fix is offered exactly at the offsets inside a `<selection>`, both
    /// ends included. Passes without checking under a test wrapping, like
    /// `RsAnnotationTestFixture`.
    #[track_caller]
    pub fn check_fix_available_in_selection_only(
        &self,
        fix_name: &str,
        before: &str,
        flags: HighlightFlags,
    ) {
        self.base.run(|fixture| {
            if fixture.config().test_wrapping != TestWrapping::None {
                return;
            }
            let expected = self.configure(
                fixture,
                &before.replace("<selection>", "<selection><caret>"),
            );
            self.check_highlighting(
                fixture,
                &expected,
                HighlightFlags {
                    ignore_extra_highlighting: false,
                    ..flags
                },
            );
            let request = self.request(fixture);
            check_available_in_selections_only(fixture, |fixture| {
                Self::filter_available_intentions(fixture, &request, fix_name).len() == 1
            });
        });
    }

    /// `filterAvailableIntentions(hint)`: the available fixes and intentions whose text starts
    /// with `hint`.
    #[track_caller]
    fn filter_available_intentions(
        fixture: &mut TestFixture,
        request: &HighlightRequest,
        hint: &str,
    ) -> Vec<String> {
        let hooks = fixture.hooks().clone();
        let available = fixture
            .with_editor(|db, editor| expect_hook(hooks.available_intentions(db, editor, request)));
        available
            .into_iter()
            .filter(|it| it.starts_with(hint))
            .collect()
    }

    /// `findSingleIntention(fixName)` followed by `launchAction`.
    #[track_caller]
    pub(super) fn apply_fix(fixture: &mut TestFixture, request: &HighlightRequest, fix_name: &str) {
        let matching = Self::filter_available_intentions(fixture, request, fix_name);
        let hooks = fixture.hooks().clone();
        let [action] = matching.as_slice() else {
            let available = fixture.with_editor(|db, editor| {
                expect_hook(hooks.available_intentions(db, editor, request))
            });
            panic!("Expected a single `{fix_name}` intention, available: {available:?}");
        };
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.apply_intention(db, editor, request, action))
        });
    }

    #[track_caller]
    fn check_fix_is_not_available(&self, fixture: &mut TestFixture, fix_name: &str) {
        let request = self.request(fixture);
        assert!(
            Self::filter_available_intentions(fixture, &request, fix_name).is_empty(),
            "Fix {fix_name} should not be possible to apply."
        );
    }

    /// `checkFixByText(fixName, before, after, checkWarn, checkInfo, checkWeakWarn)`.
    #[track_caller]
    pub fn check_fix_by_text_with(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
    ) {
        self.base
            .run(|fixture| self.fix_by_text(fixture, fix_name, before, after, flags));
    }

    #[track_caller]
    pub(super) fn fix_by_text(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
    ) {
        Self::check_warning_flags(before, flags);
        let expected = self.configure(fixture, before);
        self.check_highlighting(fixture, &expected, flags);
        Self::apply_fix(fixture, &self.request(fixture), fix_name);
        fixture.unwrap_test_wrapping();
        fixture.check_result(&replace_caret_marker(&trim_indent(after)));
    }

    /// `checkFixByTextWithLiveTemplate(fixName, before, toType, after, checkWarn, checkInfo,
    /// checkWeakWarn)`: the fix starts a template, which typing `to_type` finishes.
    #[track_caller]
    pub fn check_fix_by_text_with_live_template(
        &self,
        fix_name: &str,
        before: &str,
        to_type: &str,
        after: &str,
        flags: HighlightFlags,
    ) {
        self.base.run(|fixture| {
            Self::check_warning_flags(before, flags);
            let expected = self.configure(fixture, before);
            self.check_highlighting(fixture, &expected, flags);
            Self::apply_fix(fixture, &self.request(fixture), fix_name);
            assert!(
                fixture.editor().template_state().is_some(),
                "no template is running after `{fix_name}`"
            );
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, to_type)));
            assert!(
                fixture.editor().template_state().is_none(),
                "the template is still running after typing {to_type:?}"
            );
            fixture.unwrap_test_wrapping();
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    #[track_caller]
    pub fn check_fix_by_text(&self, fix_name: &str, before: &str, after: &str) {
        self.check_fix_by_text_with(fix_name, before, after, HighlightFlags::default());
    }

    /// `checkFixByTextWithoutHighlighting(fixName, before, after)`.
    #[track_caller]
    pub fn check_fix_by_text_without_highlighting(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
    ) {
        self.base
            .run(|fixture| self.fix_by_text_without_highlighting(fixture, fix_name, before, after));
    }

    #[track_caller]
    pub(super) fn fix_by_text_without_highlighting(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        before: &str,
        after: &str,
    ) {
        self.configure(fixture, before);
        Self::apply_fix(fixture, &self.request(fixture), fix_name);
        fixture.unwrap_test_wrapping();
        fixture.check_result(&replace_caret_marker(&trim_indent(after)));
    }

    /// `checkFixIsUnavailable(fixName, text, ...)`.
    #[track_caller]
    pub fn check_fix_is_unavailable_with(&self, fix_name: &str, text: &str, flags: HighlightFlags) {
        self.base
            .run(|fixture| self.fix_is_unavailable(fixture, fix_name, text, flags));
    }

    #[track_caller]
    pub(super) fn fix_is_unavailable(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        text: &str,
        flags: HighlightFlags,
    ) {
        Self::check_warning_flags(text, flags);
        let expected = self.configure(fixture, text);
        self.check_highlighting(fixture, &expected, flags);
        self.check_fix_is_not_available(fixture, fix_name);
    }

    /// `checkFixIsUnavailableByFileTree(fixName, text, ..., stubOnly)`.
    #[track_caller]
    pub fn check_fix_is_unavailable_by_file_tree(
        &self,
        fix_name: &str,
        text: &str,
        flags: HighlightFlags,
        stub_only: bool,
    ) {
        self.base.run(|fixture| {
            self.fix_is_unavailable_by_file_tree(fixture, fix_name, text, flags, stub_only)
        });
    }

    #[track_caller]
    pub(super) fn fix_is_unavailable_by_file_tree(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        text: &str,
        flags: HighlightFlags,
        stub_only: bool,
    ) {
        Self::check_warning_flags(text, flags);
        let (project, expected) = self.configure_by_file_tree_with_markup(fixture, text, true);
        if stub_only {
            let caret_file = project.file_with_caret().to_owned();
            fixture.check_ast_not_loaded(move |path| {
                !path.as_str().ends_with(&caret_file) && !path.is_macro()
            });
        }
        self.check_highlighting(fixture, &expected, flags);
        fixture.allow_ast_loading();
        self.check_fix_is_not_available(fixture, fix_name);
    }

    #[track_caller]
    pub fn check_fix_is_unavailable(&self, fix_name: &str, text: &str) {
        self.check_fix_is_unavailable_with(fix_name, text, HighlightFlags::default());
    }
}
