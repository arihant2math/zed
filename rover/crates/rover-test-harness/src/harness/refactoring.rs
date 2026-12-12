//! Refactoring test bases: rename, inline, extract function, move and code generation.

use std::collections::BTreeSet;

use rover_ide::refactoring::inline_value::InlineValueMode;
use smol_str::SmolStr;

use super::base::check_by_text;
use crate::file_tree::{FileTree, file_tree_from_text};
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{HookError, HookResult, RefactoringRequest, expect_hook};
use crate::markers::{has_caret_marker, replace_caret_marker, replace_selection_marker};
use crate::util::trim_indent;

test_base!(
    /// `RsRefactoringTestBase`: a refactoring invoked at the caret.
    RsRefactoringTestBase {
        kind: SmolStr,
        options: serde_json::Value
    }
);

impl RsRefactoringTestBase {
    pub fn new(kind: &str, options: serde_json::Value) -> RsRefactoringTestBase {
        RsRefactoringTestBase {
            base: RsTestBase::new(),
            kind: SmolStr::new(kind),
            options,
        }
    }

    #[track_caller]
    fn perform(&self, fixture: &mut TestFixture, options: serde_json::Value) {
        let hooks = fixture.hooks().clone();
        let request = RefactoringRequest {
            kind: self.kind.clone(),
            options,
        };
        fixture.with_editor(|db, editor| expect_hook(hooks.refactor(db, editor, &request)));
    }

    /// `checkByText(before, after) { refactor }`, or a directory check for `//-` fixtures.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        self.do_test_with_trim(before, after, true);
    }

    /// Like [`RsRefactoringTestBase::do_test`] for a single-file fixture, with the options
    /// computed from the configured fixture, e.g. from the elements at its markers.
    #[track_caller]
    pub fn do_test_with_options(
        &self,
        before: &str,
        after: &str,
        options: impl Fn(&TestFixture) -> serde_json::Value,
    ) {
        self.base.run(|fixture| {
            check_by_text(
                fixture,
                &trim_indent(before),
                &trim_indent(after),
                "main.rs",
                |it| {
                    let options = options(it);
                    self.perform(it, options)
                },
            );
        });
    }

    /// Like [`RsRefactoringTestBase::do_test`], trimming the indent of single-file fixtures
    /// only if `trim` is set, like `checkEditorAction(..., trimIndent)`.
    #[track_caller]
    pub fn do_test_with_trim(&self, before: &str, after: &str, trim: bool) {
        let trim_if_needed = |text: &str| {
            if trim {
                trim_indent(text)
            } else {
                text.to_owned()
            }
        };
        self.base.run(|fixture| {
            if before.contains("//-") {
                fixture.configure_by_file_tree(before);
                self.perform(fixture, self.options.clone());
                fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
            } else {
                check_by_text(
                    fixture,
                    &trim_if_needed(before),
                    &trim_if_needed(after),
                    "main.rs",
                    |it| self.perform(it, self.options.clone()),
                );
            }
        });
    }

    /// The refactoring fails with a panic (an error hint in IntelliJ).
    #[track_caller]
    pub fn do_error_test(&self, code: &str) -> String {
        let message = std::cell::RefCell::new(String::new());
        self.check_error(code, |it| *message.borrow_mut() = it.to_owned());
        message.into_inner()
    }

    /// Like [`RsRefactoringTestBase::do_error_test`], checking the error message inside the
    /// test run.
    #[track_caller]
    pub fn check_error(&self, code: &str, check: impl Fn(&str)) {
        self.base.run(|fixture| {
            fixture.inline_main(&trim_indent(code));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.perform(fixture, self.options.clone())
            }));
            match result {
                Ok(()) => panic!("No error was raised by the `{}` refactoring", self.kind),
                Err(payload) if payload.is::<crate::hooks::HookError>() => {
                    std::panic::resume_unwind(payload)
                }
                Err(payload) => check(&crate::util::panic_message(payload.as_ref())),
            }
        });
    }
}

test_base!(
    /// `RenameTest`: `myFixture.renameElement(myFixture.elementAtCaret, newName)`, checked by
    /// text or by directory.
    RsRenameTestBase {}
);

impl Default for RsRenameTestBase {
    fn default() -> Self {
        RsRenameTestBase::new()
    }
}

impl RsRenameTestBase {
    pub fn new() -> RsRenameTestBase {
        RsRenameTestBase {
            base: RsTestBase::new(),
        }
    }

    /// Renames the element at the caret, a `RenameProcessor` refusing to proceed on conflicts
    /// with `BaseRefactoringProcessor.ConflictsInTestsException`; `search_in_comments` renames
    /// the occurrences in comments and strings too.
    fn rename(
        fixture: &mut TestFixture,
        new_name: &str,
        search_in_comments: bool,
    ) -> HookResult<()> {
        let hooks = fixture.hooks().clone();
        let request = RefactoringRequest {
            kind: SmolStr::new_static("rename"),
            options: serde_json::json!({
                "new_name": new_name,
                "search_in_comments": search_in_comments,
            }),
        };
        fixture.with_editor(|db, editor| hooks.refactor(db, editor, &request))
    }

    /// `doTest(newName, before, after)`: `checkByText(before, after) { renameElement(
    /// elementAtCaret, newName, searchInComments = true, searchTextOccurrences = true) }`.
    #[track_caller]
    pub fn do_test(&self, new_name: &str, before: &str, after: &str) {
        self.base.run(|fixture| {
            check_by_text(
                fixture,
                &trim_indent(before),
                &trim_indent(after),
                "main.rs",
                |it| expect_hook(Self::rename(it, new_name, true)),
            );
        });
    }

    /// `doTestByFileTree(newName, before, after)`: `checkByDirectory(before, after)` renaming
    /// at the caret of the file with the caret.
    #[track_caller]
    pub fn do_test_by_file_tree(&self, new_name: &str, before: &str, after: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_file_tree(before);
            expect_hook(Self::rename(fixture, new_name, false));
            fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
        });
    }

    /// `doTestWithConflicts(newName, code, conflicts)`: the rename is refused with exactly
    /// `conflicts`.
    #[track_caller]
    pub fn do_test_with_conflicts(&self, new_name: &str, code: &str, conflicts: &[&str]) {
        self.base.run(|fixture| {
            let code = trim_indent(code);
            fixture.inline_main(&code);
            match Self::rename(fixture, new_name, true) {
                Ok(()) => {
                    fixture.unwrap_test_wrapping();
                    fixture.check_result(&replace_caret_marker(&code));
                    panic!("Conflicts {conflicts:?} missing");
                }
                Err(HookError::Conflicts(actual)) => {
                    let actual: BTreeSet<&str> = actual.iter().map(String::as_str).collect();
                    let expected: BTreeSet<&str> = conflicts.iter().copied().collect();
                    assert_eq!(actual, expected);
                }
                Err(error) => expect_hook(Err(error)),
            }
        });
    }
}

test_base!(
    /// `RsInlineTestBase`: the `Inline` refactoring.
    RsInlineTestBase {}
);

impl Default for RsInlineTestBase {
    fn default() -> Self {
        RsInlineTestBase::new()
    }
}

impl RsInlineTestBase {
    pub fn new() -> RsInlineTestBase {
        RsInlineTestBase {
            base: RsTestBase::new(),
        }
    }

    fn refactoring(&self) -> RsRefactoringTestBase {
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("inline"),
            options: serde_json::Value::Null,
        }
    }

    /// `doTest(before, after)`.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        assert!(
            has_caret_marker(before),
            "`before` must have a caret marker"
        );
        self.refactoring().do_test(before, after);
    }

    /// `doUnavailableTest(code)`: the `Inline` action is disabled, no inline handler accepts
    /// the element at the caret.
    #[track_caller]
    pub fn do_unavailable_test(&self, code: &str) {
        self.refactoring().check_error(code, |message| {
            assert!(
                message.contains("There is no element to inline")
                    || message.contains("The element cannot be inlined"),
                "the `Inline` action should be disabled, but it failed with `{message}`"
            );
        });
    }

    /// `expectError<RefactoringErrorHintException>(code)`: the `Inline` action fails with an
    /// error hint.
    #[track_caller]
    pub fn expect_error(&self, code: &str) {
        assert!(has_caret_marker(code), "`code` must have a caret marker");
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let hooks = fixture.hooks().clone();
            let request = RefactoringRequest {
                kind: SmolStr::new_static("inline"),
                options: serde_json::Value::Null,
            };
            match fixture.with_editor(|db, editor| hooks.refactor(db, editor, &request)) {
                Ok(()) => panic!("Expected exception `RefactoringErrorHintException`"),
                Err(HookError::Failed(_)) => {}
                Err(error @ HookError::Conflicts(_)) => panic!(
                    "Expected exception `RefactoringErrorHintException`, got conflicts: {error}"
                ),
                Err(error) => expect_hook(Err(error)),
            }
        });
    }
}

test_base!(
    /// `RsInlineValueTest`: the `Inline` action with the inline mode answered by
    /// `withMockInlineValueMode`.
    RsInlineValueTestBase {}
);

impl Default for RsInlineValueTestBase {
    fn default() -> Self {
        RsInlineValueTestBase::new()
    }
}

impl RsInlineValueTestBase {
    pub fn new() -> RsInlineValueTestBase {
        RsInlineValueTestBase {
            base: RsTestBase::new(),
        }
    }

    fn refactoring(&self, mode: InlineValueMode) -> RsRefactoringTestBase {
        let mode = match mode {
            InlineValueMode::InlineThisOnly => "InlineThisOnly",
            InlineValueMode::InlineAllAndKeepOriginal => "InlineAllAndKeepOriginal",
            InlineValueMode::InlineAllAndRemoveOriginal => "InlineAllAndRemoveOriginal",
        };
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("inline"),
            options: serde_json::json!({ "mode": mode }),
        }
    }

    /// `doTest(before, after, mode)`: `checkEditorAction(before, after, "Inline")` under
    /// `withMockInlineValueMode(mode)`.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str, mode: InlineValueMode) {
        self.refactoring(mode).do_test(before, after);
    }

    /// `checkError(code, errorMessage)`: the `Inline` action fails with `error_message`.
    #[track_caller]
    pub fn check_error(&self, code: &str, error_message: &str) {
        self.refactoring(InlineValueMode::InlineAllAndRemoveOriginal)
            .check_error(code, |message| assert_eq!(error_message, message));
    }
}

test_base!(
    /// `RsExtractFunctionTest`: the `ExtractMethod` action on the selection, with the mock
    /// dialog answering a function name, its visibility and parameter overrides.
    RsExtractFunctionTestBase {}
);

impl Default for RsExtractFunctionTestBase {
    fn default() -> Self {
        RsExtractFunctionTestBase::new()
    }
}

/// The answers of the mock extract function dialog, `withMockExtractFunctionUi`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractFunctionAnswers {
    pub name: String,
    pub public: bool,
    /// Parameters to deselect, by name.
    pub no_selected: Vec<String>,
    /// Parameter mutability to force, by name.
    pub mutability_override: Vec<(String, bool)>,
}

impl ExtractFunctionAnswers {
    pub fn named(name: &str) -> ExtractFunctionAnswers {
        ExtractFunctionAnswers {
            name: name.to_owned(),
            ..ExtractFunctionAnswers::default()
        }
    }

    /// The options of the `extract_function` [`RefactoringRequest`].
    pub fn to_options(&self) -> serde_json::Value {
        let mutability: serde_json::Map<String, serde_json::Value> = self
            .mutability_override
            .iter()
            .map(|(name, mutable)| (name.clone(), serde_json::Value::Bool(*mutable)))
            .collect();
        serde_json::json!({
            "name": self.name,
            "public": self.public,
            "no_selected": self.no_selected,
            "mutability_override": mutability,
        })
    }
}

impl RsExtractFunctionTestBase {
    pub fn new() -> RsExtractFunctionTestBase {
        RsExtractFunctionTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, expected, name, pub, noSelected, mutabilityOverride)`: `/*selection*/`
    /// markers become `<selection>` markers and the texts are not trimmed.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected: &str, answers: &ExtractFunctionAnswers) {
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("extract_function"),
            options: answers.to_options(),
        }
        .do_test_with_trim(&replace_selection_marker(code), expected, false);
    }
}

test_base!(
    /// `RsMoveTopLevelItemsTestBase`: moves the items at the caret or selection into the module
    /// marked with `/*target*/`.
    RsMoveTopLevelItemsTestBase {}
);

impl Default for RsMoveTopLevelItemsTestBase {
    fn default() -> Self {
        RsMoveTopLevelItemsTestBase::new()
    }
}

impl RsMoveTopLevelItemsTestBase {
    pub fn new() -> RsMoveTopLevelItemsTestBase {
        RsMoveTopLevelItemsTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    fn target(fixture: &TestFixture, tree: &FileTree) -> serde_json::Value {
        let (path, text) = tree
            .files()
            .into_iter()
            .find_map(|(path, text)| {
                Some((path, text?.to_owned())).filter(|(_, it)| it.contains("/*target*/"))
            })
            .expect("No `/*target*/` marker");
        let offset = text
            .find("/*target*/")
            .expect("invariant: the marker is in the file");
        serde_json::json!({
            "target_file": fixture.path(&path).url(),
            "target_offset": offset,
        })
    }

    /// Creates `before`, opens the file with the caret or selection and performs the move into
    /// the module at the `/*target*/` marker.
    #[track_caller]
    fn perform_move(fixture: &mut TestFixture, before: &str) -> HookResult<()> {
        let tree = file_tree_from_text(before);
        let options = Self::target(fixture, &tree);
        Self::perform_move_with(fixture, &tree, options)
    }

    /// Creates `tree`, opens the file with the caret or selection and performs the move with
    /// `options`.
    #[track_caller]
    fn perform_move_with(
        fixture: &mut TestFixture,
        tree: &FileTree,
        options: serde_json::Value,
    ) -> HookResult<()> {
        let project = fixture.create_file_tree(tree);
        fixture.configure_from_temp_project_file(project.file_with_caret_or_selection());
        let hooks = fixture.hooks().clone();
        let request = RefactoringRequest {
            kind: SmolStr::new("move_top_level_items"),
            options,
        };
        fixture.with_editor(|db, editor| hooks.refactor(db, editor, &request))
    }

    /// `doTest(before, after)`.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            expect_hook(Self::perform_move(fixture, before));
            fixture.commit_editor();
            file_tree_from_text(after).assert_equals(fixture.db(), fixture.project_dir());
        });
    }

    /// `doTestCreateFile(targetFile, before, after)`: moves the items into the file at
    /// `target_file`, relative to the project directory, creating it when missing.
    #[track_caller]
    pub fn do_test_create_file(&self, target_file: &str, before: &str, after: &str) {
        self.base.run(|fixture| {
            let tree = file_tree_from_text(before);
            let options = serde_json::json!({
                "target_file_path": fixture.path(target_file).url(),
            });
            expect_hook(Self::perform_move_with(fixture, &tree, options));
            fixture.commit_editor();
            file_tree_from_text(after).assert_equals(fixture.db(), fixture.project_dir());
        });
    }

    /// `doTestConflictsError(before)`: the move is refused because of conflicts.
    #[track_caller]
    pub fn do_test_conflicts_error(&self, before: &str) {
        self.base
            .run(|fixture| match Self::perform_move(fixture, before) {
                Err(HookError::Conflicts(_)) => {}
                Ok(()) => panic!("Expected exception `ConflictsInTestsException`"),
                Err(error) => expect_hook(Err(error)),
            });
    }

    /// `doTestNoConflicts(before)`: the move is performed without conflicts.
    #[track_caller]
    pub fn do_test_no_conflicts(&self, before: &str) {
        self.base
            .run(|fixture| expect_hook(Self::perform_move(fixture, before)));
    }
}

/// A member offered by the trait member chooser of `ImplementMembersHandlerTest`, as
/// `ImplementMemberSelection(member, byDefault, isSelected)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplementMemberSelection {
    /// The member as presented, e.g. `f() -> (R, R)`.
    pub member: String,
    /// Whether the chooser preselects the member.
    pub by_default: bool,
    /// Whether the user selects the member.
    pub is_selected: bool,
}

impl ImplementMemberSelection {
    /// A member selected by the user exactly when it is preselected.
    pub fn new(member: &str, by_default: bool) -> ImplementMemberSelection {
        ImplementMemberSelection {
            member: member.to_owned(),
            by_default,
            is_selected: by_default,
        }
    }

    pub fn selected(mut self, is_selected: bool) -> ImplementMemberSelection {
        self.is_selected = is_selected;
        self
    }
}

test_base!(
    /// `ImplementMembersHandlerTest`: the `ImplementMethods` action with a mocked trait member
    /// chooser.
    RsImplementMembersTestBase {}
);

impl Default for RsImplementMembersTestBase {
    fn default() -> Self {
        RsImplementMembersTestBase::new()
    }
}

impl RsImplementMembersTestBase {
    pub fn new() -> RsImplementMembersTestBase {
        RsImplementMembersTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, chooser, expected)`: the chooser offers exactly the `chooser` members,
    /// preselects those `byDefault` and implements those `isSelected`.
    #[track_caller]
    pub fn do_test(&self, code: &str, chooser: &[ImplementMemberSelection], expected: &str) {
        let rows: Vec<serde_json::Value> = chooser
            .iter()
            .map(|it| {
                serde_json::json!({
                    "member": it.member,
                    "by_default": it.by_default,
                    "is_selected": it.is_selected,
                })
            })
            .collect();
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("implement_members"),
            options: serde_json::json!({ "chooser": rows }),
        }
        .do_test(code, expected);
    }
}

/// A field offered by the struct member chooser of `RsGenerateBaseTest`, as
/// `MemberSelection(member, isSelected)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructMemberSelection {
    /// The field as presented, e.g. `a: i32`.
    pub member: String,
    /// Whether the user selects the field.
    pub is_selected: bool,
}

impl StructMemberSelection {
    pub fn new(member: &str, is_selected: bool) -> StructMemberSelection {
        StructMemberSelection {
            member: member.to_owned(),
            is_selected,
        }
    }
}

test_base!(
    /// `RsGenerateBaseTest`: the generate action `generateId` with a mocked struct member
    /// chooser.
    RsGenerateBaseTest {
        generate_id: String
    }
);

impl RsGenerateBaseTest {
    pub fn new(generate_id: &str) -> RsGenerateBaseTest {
        RsGenerateBaseTest {
            base: RsTestBase::new(),
            generate_id: generate_id.to_owned(),
        }
    }

    /// `doTest(code, chooser, expected)`: the chooser offers exactly the `chooser` members and
    /// the action generates code for those selected.
    #[track_caller]
    pub fn do_test(&self, code: &str, chooser: &[StructMemberSelection], expected: &str) {
        let rows: Vec<serde_json::Value> = chooser
            .iter()
            .map(|it| serde_json::json!({ "member": it.member, "is_selected": it.is_selected }))
            .collect();
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("generate"),
            options: serde_json::json!({ "action": self.generate_id, "chooser": rows }),
        }
        .do_test(code, expected);
    }

    /// `doUnavailableTest(code)`: the action is disabled at the caret.
    #[track_caller]
    pub fn do_unavailable_test(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(&trim_indent(code));
            let hooks = fixture.hooks().clone();
            let enabled = expect_hook(fixture.with_editor(|db, editor| {
                hooks.is_editor_action_enabled(db, editor, &self.generate_id)
            }));
            assert!(!enabled, "`{}` is enabled", self.generate_id);
        });
    }
}
