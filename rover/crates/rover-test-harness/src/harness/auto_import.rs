//! The auto-import quick fix test base.

use std::sync::Arc;

use rover_base::text::TextSize;
use rover_core::import::ImportCandidate;
use rover_db::RoverDb;
use rover_ide::inspections::import::auto_import_fix::AutoImportFix;
use rover_ide::inspections::import::ui::{ImportItemUi, with_mock_import_item_ui};

use super::annotation::{HighlightFlags, RsAnnotationTestBase};
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::expect_hook;

test_base!(
    /// `AutoImportFixTestBase`: `RsInspectionsTestBase(RsUnresolvedReferenceInspection::class)`
    /// checking `AutoImportFix` with `ignoreWithoutQuickFix = false`.
    AutoImportFixTestBase {}
);

impl Default for AutoImportFixTestBase {
    fn default() -> AutoImportFixTestBase {
        AutoImportFixTestBase::new()
    }
}

impl AutoImportFixTestBase {
    const INSPECTION: &str = "RsUnresolvedReferenceInspection";

    pub fn new() -> AutoImportFixTestBase {
        AutoImportFixTestBase {
            base: RsTestBase::new(),
        }
    }

    fn annotation_base(&self) -> RsAnnotationTestBase {
        let mut annotation = RsAnnotationTestBase::with_inspection(Self::INSPECTION)
            .inspection_option(Self::INSPECTION, "ignoreWithoutQuickFix", false.into());
        annotation.base = self.base.clone();
        annotation
    }

    fn fix_name() -> String {
        AutoImportFix::intention_name()
    }

    /// `checkNoChangeAfterOptimizeImports`.
    #[track_caller]
    fn check_no_change_after_optimize_imports(fixture: &mut TestFixture) {
        fixture.commit_editor();
        let text = fixture.file_text();
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.perform_editor_action(db, editor, "OptimizeImports"))
        });
        fixture.check_result(&text);
    }

    /// `doTest(checkOptimizeImports, action)`.
    #[track_caller]
    fn do_test(
        &self,
        check_optimize_imports: bool,
        action: impl Fn(&RsAnnotationTestBase, &mut TestFixture, &str),
    ) {
        let annotation = self.annotation_base();
        let fix_name = Self::fix_name();
        annotation.run(|fixture| {
            action(&annotation, fixture, &fix_name);
            if check_optimize_imports {
                Self::check_no_change_after_optimize_imports(fixture);
            }
        });
    }

    /// `checkAutoImportFixIsUnavailable(text)`.
    #[track_caller]
    pub fn check_auto_import_fix_is_unavailable(&self, text: &str) {
        self.do_test(false, |annotation, fixture, fix_name| {
            annotation.fix_is_unavailable(fixture, fix_name, text, HighlightFlags::default())
        });
    }

    /// `checkAutoImportFixIsUnavailableByFileTree(text)`.
    #[track_caller]
    pub fn check_auto_import_fix_is_unavailable_by_file_tree(&self, text: &str) {
        self.do_test(false, |annotation, fixture, fix_name| {
            annotation.fix_is_unavailable_by_file_tree(
                fixture,
                fix_name,
                text,
                HighlightFlags::default(),
                true,
            )
        });
    }

    /// `checkAutoImportFixByText(before, after, checkOptimizeImports)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_text(
        &self,
        before: &str,
        after: &str,
        check_optimize_imports: bool,
    ) {
        self.do_test(check_optimize_imports, |annotation, fixture, fix_name| {
            annotation.fix_by_text(fixture, fix_name, before, after, HighlightFlags::default())
        });
    }

    /// `checkAutoImportFixByTextWithoutHighlighting(before, after)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_text_without_highlighting(&self, before: &str, after: &str) {
        self.do_test(true, |annotation, fixture, fix_name| {
            annotation.fix_by_text_without_highlighting(fixture, fix_name, before, after)
        });
    }

    /// `checkAutoImportFixByFileTree(before, after, checkOptimizeImports)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_file_tree(
        &self,
        before: &str,
        after: &str,
        check_optimize_imports: bool,
    ) {
        self.do_test(check_optimize_imports, |annotation, fixture, fix_name| {
            let flags = HighlightFlags::default();
            annotation.fix_by_file_tree(fixture, fix_name, before, after, flags, true)
        });
    }

    /// `checkAutoImportFixByFileTreeWithoutHighlighting(before, after)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_file_tree_without_highlighting(
        &self,
        before: &str,
        after: &str,
    ) {
        self.do_test(true, |annotation, fixture, fix_name| {
            annotation.fix_by_file_tree_without_highlighting(fixture, fix_name, before, after)
        });
    }

    /// `checkAutoImportFixByTextWithMultipleChoice(before, expectedElements, choice, after)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_text_with_multiple_choice(
        &self,
        before: &str,
        expected_elements: &[&str],
        choice: &str,
        after: &str,
    ) {
        self.do_test(true, |annotation, fixture, fix_name| {
            check_auto_import_with_multiple_choice(expected_elements, Some(choice), || {
                annotation.fix_by_text(fixture, fix_name, before, after, HighlightFlags::default())
            });
        });
    }

    /// `checkAutoImportFixByFileTreeWithMultipleChoice(before, expectedElements, choice,
    /// after)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_file_tree_with_multiple_choice(
        &self,
        before: &str,
        expected_elements: &[&str],
        choice: &str,
        after: &str,
    ) {
        self.do_test(true, |annotation, fixture, fix_name| {
            check_auto_import_with_multiple_choice(expected_elements, Some(choice), || {
                let flags = HighlightFlags::default();
                annotation.fix_by_file_tree(fixture, fix_name, before, after, flags, true)
            });
        });
    }

    /// `checkAutoImportVariantsByText(before, expectedElements)`: the fix offers exactly the
    /// paths `expected_elements` to choose from.
    #[track_caller]
    pub fn check_auto_import_variants_by_text(&self, before: &str, expected_elements: &[&str]) {
        self.do_test(true, |annotation, fixture, fix_name| {
            check_auto_import_with_multiple_choice(expected_elements, None, || {
                annotation.configure(fixture, before);
                RsAnnotationTestBase::apply_fix(fixture, &annotation.request(fixture), fix_name);
            });
        });
    }
}

/// The import chooser of `checkAutoImportWithMultipleChoice`: records the offered paths and
/// chooses `choice`.
struct MockImportItemUi {
    choice: Option<String>,
    offered: std::sync::Mutex<Option<Vec<String>>>,
}

impl ImportItemUi for MockImportItemUi {
    fn choose_item(&self, _db: &RoverDb, items: &[ImportCandidate]) -> Option<ImportCandidate> {
        let offered: Vec<String> = items
            .iter()
            .map(|it| it.info.use_path().to_owned())
            .collect();
        let chosen = self.choice.as_deref().map(|choice| {
            items
                .iter()
                .find(|it| it.info.use_path() == choice)
                .cloned()
                .unwrap_or_else(|| panic!("Can't find `{choice}` in `{offered:?}`"))
        });
        *self.offered.lock().expect("invariant: not poisoned") = Some(offered);
        chosen
    }
}

/// `checkAutoImportWithMultipleChoice(expectedElements, choice, action)`: `action` asks to
/// choose among exactly `expected_elements`, and `choice` is chosen.
#[track_caller]
pub(super) fn check_auto_import_with_multiple_choice(
    expected_elements: &[&str],
    choice: Option<&str>,
    action: impl FnOnce(),
) {
    let ui = Arc::new(MockImportItemUi {
        choice: choice.map(str::to_owned),
        offered: std::sync::Mutex::new(None),
    });
    with_mock_import_item_ui(ui.clone(), action);
    let offered = ui
        .offered
        .lock()
        .expect("invariant: not poisoned")
        .take()
        .expect("`chooseItem` was not called");
    assert_eq!(expected_elements, offered.as_slice());
}

/// Checks that `is_available` holds exactly at the offsets of the open file inside a
/// selection, both ends included, the loop of `checkAvailableInSelectionOnly`.
#[track_caller]
pub(super) fn check_available_in_selections_only(
    fixture: &mut TestFixture,
    is_available: impl Fn(&mut TestFixture) -> bool,
) {
    let selections = fixture.all_selections();
    let text = fixture.file_text();
    for (pos, _) in text.char_indices() {
        let pos = TextSize::of(&text[..pos]);
        fixture.editor_mut().move_caret_to_offset(pos);
        let expect_available = selections
            .iter()
            .any(|it| it.start() <= pos && pos <= it.end());
        let available = is_available(fixture);
        let state = |available: bool| {
            if available {
                "available"
            } else {
                "unavailable"
            }
        };
        assert!(
            available == expect_available,
            "Expect {}, actually {} at `{}/*caret*/{}`",
            state(expect_available),
            state(available),
            &text[..usize::from(pos)],
            &text[usize::from(pos)..]
        );
    }
}
