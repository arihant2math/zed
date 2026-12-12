//! Copy-paste processor test bases.

use rover_ide::typing::paste::{Transferable, convert_json_with_serde_present};

use crate::file_tree::file_tree_from_text;
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::expect_hook;
use crate::markers::extract_carets;

test_base!(
    /// `RsConvertJsonToStructCopyPasteTest`: pastes JSON and checks the converted structs.
    RsConvertJsonToStructCopyPasteTestBase {}
);

impl Default for RsConvertJsonToStructCopyPasteTestBase {
    fn default() -> Self {
        RsConvertJsonToStructCopyPasteTestBase::new()
    }
}

impl RsConvertJsonToStructCopyPasteTestBase {
    pub fn new() -> RsConvertJsonToStructCopyPasteTestBase {
        RsConvertJsonToStructCopyPasteTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doCopyPasteTest(before, after, toPaste, hasSerde)`.
    #[track_caller]
    pub fn do_copy_paste_test(&self, before: &str, after: &str, to_paste: &str, has_serde: bool) {
        self.do_test(before, after, to_paste, has_serde, |_| {});
    }

    /// `doCopyPasteTestWithLiveTemplate(before, after, toPaste, toType, hasSerde)`: types
    /// `to_type` into the template started by the paste, which must finish it.
    #[track_caller]
    pub fn do_copy_paste_test_with_live_template(
        &self,
        before: &str,
        after: &str,
        to_paste: &str,
        to_type: &str,
        has_serde: bool,
    ) {
        self.do_test(before, after, to_paste, has_serde, |fixture| {
            assert!(
                fixture.editor().template_state().is_some(),
                "no template is running after the paste"
            );
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, to_type)));
            assert!(
                fixture.editor().template_state().is_none(),
                "the template is still running after typing {to_type:?}"
            );
        });
    }

    #[track_caller]
    fn do_test(
        &self,
        before: &str,
        after: &str,
        to_paste: &str,
        has_serde: bool,
        action: impl Fn(&mut TestFixture),
    ) {
        let before = file_tree_from_text(before);
        let after = file_tree_from_text(after);
        self.base.run(|fixture| {
            let project = fixture.create_file_tree(&before);
            let contents = Transferable::new(Some(to_paste.to_owned()));
            fixture.configure_from_temp_project_file(project.file_with_caret());
            convert_json_with_serde_present(has_serde, || {
                let hooks = fixture.hooks().clone();
                fixture.with_editor(|db, editor| expect_hook(hooks.paste(db, editor, &contents)));
                action(fixture);
            });
            fixture.commit_editor();
            after.assert_equals(fixture.db(), fixture.project_dir());
        });
    }
}

test_base!(
    /// `RsAddImportOnCopyPasteTest`: copies a selection and pastes it at the caret with
    /// `importOnPaste` enabled.
    RsAddImportOnCopyPasteTestBase {}
);

impl Default for RsAddImportOnCopyPasteTestBase {
    fn default() -> Self {
        RsAddImportOnCopyPasteTestBase::new()
    }
}

impl RsAddImportOnCopyPasteTestBase {
    pub fn new() -> RsAddImportOnCopyPasteTestBase {
        RsAddImportOnCopyPasteTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doCopyPasteTest(before, after)`: copies the `<selection>` of `before` and pastes it at
    /// its caret, then compares the project with `after`.
    #[track_caller]
    pub fn do_copy_paste_test(&self, before: &str, after: &str) {
        let before = file_tree_from_text(before);
        let after = file_tree_from_text(after);
        self.base.run(|fixture| {
            fixture.code_insight_settings().write().import_on_paste = true;
            let project = fixture.create_file_tree(&before);
            let selection_file = project.file_with_selection().to_owned();
            let caret_file = project.file_with_caret().to_owned();
            // Both markers of a file are extracted when it is configured; the editor then keeps
            // the caret at its marker for the paste.
            let caret_in_selection_file = (selection_file == caret_file).then(|| {
                let file_id = fixture
                    .find_file_in_temp_dir(&caret_file)
                    .unwrap_or_else(|| panic!("Can't find `{caret_file}`"));
                let text = fixture.db().file_text(file_id).unwrap_or_default();
                extract_carets(&text)
                    .carets
                    .iter()
                    .find_map(|it| it.caret)
                    .expect("no caret in the file with selection")
            });

            let hooks = fixture.hooks().clone();
            fixture.configure_from_temp_project_file(&selection_file);
            let contents = fixture.with_editor(|db, editor| expect_hook(hooks.copy(db, editor)));

            match caret_in_selection_file {
                Some(offset) => {
                    fixture.remove_secondary_carets();
                    let editor = fixture.editor_mut();
                    editor.remove_selection();
                    editor.move_caret_to_offset(offset);
                }
                None => {
                    fixture.configure_from_temp_project_file(&caret_file);
                }
            }
            fixture.with_editor(|db, editor| expect_hook(hooks.paste(db, editor, &contents)));
            fixture.commit_editor();
            after.assert_equals(fixture.db(), fixture.project_dir());
        });
    }
}
