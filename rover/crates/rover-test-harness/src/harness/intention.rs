//! The intention test base.

use rover_cargo::project::model::CargoProjectsService;
use rover_cargo::project::workspace::FeatureState;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use super::auto_import::{
    check_auto_import_with_multiple_choice, check_available_in_selections_only,
};
use super::line_markers::single_workspace_package;
use crate::file_tree::{FileTree, file_tree_from_text};
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::expect_hook;
use crate::markers::{has_caret_marker, replace_caret_marker};
use crate::util::{assert_same_lines, single_project, trim_indent};

test_base!(
    /// `RsIntentionTestBase(intentionClass)`.
    RsIntentionTestBase {
        intention: SmolStr,
        file_name: String
    }
);

impl RsIntentionTestBase {
    pub fn new(intention: &str) -> RsIntentionTestBase {
        RsIntentionTestBase {
            base: RsTestBase::new(),
            intention: SmolStr::new(intention),
            file_name: "main.rs".to_owned(),
        }
    }

    /// The `fileName` of the file the tests configure, `main.rs` by default.
    pub fn in_file(mut self, file_name: &str) -> RsIntentionTestBase {
        self.file_name = file_name.to_owned();
        self
    }

    fn is_available(fixture: &mut TestFixture, intention: &str) -> bool {
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.is_intention_available(db, editor, intention))
        })
    }

    /// `launchAction()`: invokes the intention at the caret, failing if it is unavailable.
    /// Returns the preview text when the intention supports previews.
    #[track_caller]
    pub fn launch(&self, fixture: &mut TestFixture) -> Option<String> {
        let hooks = fixture.hooks().clone();
        let intention = self.intention.clone();
        let available = Self::is_available(fixture, &intention);
        assert!(available, "Failed to find `{intention}` intention");
        fixture
            .with_editor(|db, editor| expect_hook(hooks.invoke_intention(db, editor, &intention)))
    }

    /// `doAvailableTest(before, after)`.
    #[track_caller]
    pub fn do_available_test(&self, before: &str, after: &str) {
        self.do_available_test_with_preview(before, after, None);
    }

    /// `doAvailableTest(before, after, preview)`: the preview of the intention is `preview`, or
    /// the result when `None`.
    #[track_caller]
    pub fn do_available_test_with_preview(&self, before: &str, after: &str, preview: Option<&str>) {
        self.base
            .run(|fixture| self.check_available(fixture, before, after, preview));
    }

    /// `AddFmtStringArgumentIntentionTest.doTest(before, after, fragmentText)`: the intention
    /// adds `fragment_text` as the new format argument.
    #[track_caller]
    pub fn do_add_fmt_string_argument_test(&self, before: &str, after: &str, fragment_text: &str) {
        static FRAGMENT_TEXT_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let _guard = FRAGMENT_TEXT_LOCK.lock();
        self.base.run(|fixture| {
            expect_hook(
                fixture
                    .hooks()
                    .set_add_fmt_string_argument_text(fragment_text),
            );
            self.check_available(fixture, before, after, None);
        });
    }

    #[track_caller]
    fn check_available(
        &self,
        fixture: &mut TestFixture,
        before: &str,
        after: &str,
        preview: Option<&str>,
    ) {
        let before = trim_indent(before);
        assert!(
            has_caret_marker(&before),
            "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
        );
        fixture.inline_file(&before, &self.file_name);
        let actual_preview = self.launch(fixture);
        fixture.unwrap_test_wrapping();
        fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        if let (Some(expected), Some(actual)) = (preview, actual_preview) {
            assert_same_lines(&trim_indent(expected), &actual);
        }
    }

    /// `AddImportForPatternIntentionTest.checkAutoImportVariantsByText(before,
    /// expectedElements)`: the intention offers exactly the paths `expected_elements` to import
    /// and, as none is chosen, leaves `before` unchanged.
    #[track_caller]
    pub fn check_auto_import_variants_by_text(&self, before: &str, expected_elements: &[&str]) {
        self.base.run(|fixture| {
            let before = trim_indent(before);
            check_auto_import_with_multiple_choice(expected_elements, None, || {
                fixture.inline_file(&before, &self.file_name);
                self.launch(fixture);
                fixture.unwrap_test_wrapping();
                fixture.check_result(&replace_caret_marker(&before));
            });
        });
    }

    /// `doAvailableSymmetricTest(before, after)`: the intention turns `before` into `after` and
    /// back, ignoring the caret in the results.
    #[track_caller]
    pub fn do_available_symmetric_test(&self, before: &str, after: &str) {
        self.do_available_test(before, &after.replace("/*caret*/", ""));
        self.do_available_test(after, &before.replace("/*caret*/", ""));
    }

    /// `doAvailableTestWithLiveTemplate(before, toType, after)`: the intention starts a
    /// template, which typing `to_type` finishes.
    #[track_caller]
    pub fn do_available_test_with_live_template(&self, before: &str, to_type: &str, after: &str) {
        self.base.run(|fixture| {
            let before = trim_indent(before);
            assert!(
                has_caret_marker(&before),
                "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
            );
            fixture.inline_file(&before, &self.file_name);
            self.launch(fixture);
            assert!(
                fixture.editor().template_state().is_some(),
                "no template is running after the intention"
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

    /// `doUnavailableTest(before)`.
    #[track_caller]
    pub fn do_unavailable_test(&self, before: &str) {
        self.base.run(|fixture| {
            fixture.inline_file(before, &self.file_name);
            let intention = &self.intention;
            let available = Self::is_available(fixture, intention);
            assert!(!available, "\"{intention}\" should not be available");
        });
    }

    /// `checkAvailableInSelectionOnly(code)`: the intention is available exactly at the
    /// offsets inside a `<selection>`, both ends included.
    #[track_caller]
    pub fn check_available_in_selection_only(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_file(
                &code.replace("<selection>", "<selection><caret>"),
                &self.file_name,
            );
            check_available_in_selections_only(fixture, |fixture| {
                Self::is_available(fixture, &self.intention)
            });
        });
    }

    /// Creates `before`, launches the intention at the caret and compares the project with
    /// `after`, like `ExtractInlineModuleIntentionTest.doTest(before, after)`.
    #[track_caller]
    pub fn do_test_with_trees(&self, before: &FileTree, after: &FileTree) {
        self.base.run(|fixture| {
            fixture.create_and_open_file_with_caret_marker(before);
            self.launch(fixture);
            after.assert_equals(fixture.db(), fixture.project_dir());
        });
    }

    /// `ToggleFeatureIntentionTest.doTest(code, featureName, initialState)`: with the feature
    /// `feature_name` of the workspace package set to `initial_state`, the intention at the caret
    /// of `code` flips its state, without a preview.
    #[track_caller]
    pub fn do_toggle_feature_test(
        &self,
        code: &str,
        feature_name: &str,
        initial_state: FeatureState,
    ) {
        self.base.run(|fixture| {
            let service = fixture.cargo_projects().service().clone();
            let cargo_project = single_project(service.as_ref());
            let feature = single_workspace_package(fixture)
                .features()
                .find(|it| it.name.as_str() == feature_name)
                .unwrap_or_else(|| panic!("Feature {feature_name} not found in test"));
            service.modify_features(
                &cargo_project,
                &FxHashSet::from_iter([feature]),
                initial_state,
            );

            fixture.inline_file(&trim_indent(code), &self.file_name);
            let preview = self.launch(fixture);

            assert_eq!(
                Some(!initial_state),
                single_workspace_package(fixture)
                    .feature_state()
                    .get(feature_name)
                    .copied()
            );
            assert!(
                preview.is_none(),
                "Expected no intention preview for `{}`",
                self.intention
            );
        });
    }

    /// `doAvailableTestWithFileTreeComplete(before, after)`.
    #[track_caller]
    pub fn do_available_test_with_file_tree(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_file_tree(before);
            self.launch(fixture);
            fixture.unwrap_test_wrapping();
            fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
        });
    }
}
