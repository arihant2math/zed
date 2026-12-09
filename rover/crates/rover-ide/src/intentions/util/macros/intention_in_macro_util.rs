//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/util/macros/IntentionInMacroUtil.kt

use std::cell::RefCell;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_core::macros::{
    MacroExpansionManagerExt, MappedTextRange, RangeMap, RsExpandedElement,
    RsExpandedElementPsiElementExt, RsExpandedElementRsFileExt, StickTo,
};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsPossibleMacroCall, PsiElementExt, RsPossibleMacroCallBodyExt, RsPossibleMacroCallExt,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::edit::text_diff;
use rover_db::{Change, RoverDb};
use rover_syntax::generated::SyntaxKind;

use super::rs_intention_inside_macro_expansion_context::RsIntentionInsideMacroExpansionContext;
use super::rs_intention_inside_macro_expansion_editor::RsIntentionInsideMacroExpansionEditor;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::find_element_at;
use crate::framework::editor::{Editor, RangeMarkerId};
use crate::framework::editor_ext::EditorExt;
use crate::framework::{CommonCodeStyleSettings, format_ranges};

thread_local! {
    static MUTABLE_EXPANSION_FILE_COPY: RefCell<Option<RsFile>> = const { RefCell::new(None) };
    static COPY_SESSIONS: RefCell<Vec<CopySession>> = const { RefCell::new(Vec::new()) };
}

static COPY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The state of an action running on a copy of a macro expansion. The copy is a file of the
/// database; the changes the action makes to it are carried over to the macro call body in the
/// original file when the session is synchronized.
struct CopySession {
    copy_file_id: FileId,
    context: RsIntentionInsideMacroExpansionContext,
    ranges: MutableRangeMap,
    synced_text: String,
    initial_mapped_offset: Option<TextSize>,
}

/// The caret and the selection of the editor of the expansion copy.
struct CopyEditorState {
    caret: TextSize,
    selection: Option<TextRange>,
}

impl CopyEditorState {
    fn of(editor: &Editor) -> CopyEditorState {
        CopyEditorState {
            caret: editor.caret_offset(),
            selection: editor.selection_range(),
        }
    }
}

/// The editor the action runs with: the editor of the expansion copy standing for the original
/// editor or, if there is none, a headless editor of the original file.
enum OriginalEditor {
    Copy(RsIntentionInsideMacroExpansionEditor),
    Headless(Editor),
}

impl OriginalEditor {
    fn original_mut(&mut self) -> &mut Editor {
        match self {
            OriginalEditor::Copy(editor) => editor.original_editor_mut(),
            OriginalEditor::Headless(editor) => editor,
        }
    }
}

/// Removes the session and the copy file when the action is done with them.
struct CopyFileGuard<'a> {
    db: &'a RoverDb,
    file_id: FileId,
    path: String,
}

impl Drop for CopyFileGuard<'_> {
    fn drop(&mut self) {
        take_session(self.file_id);
        let mut change = Change::new();
        change.delete_macro_expansion(&self.path);
        if let Err(error) = self.db.apply_change(change) {
            tracing::warn!(
                "cannot delete the macro expansion copy {}: {error}",
                self.path
            );
        }
    }
}

fn take_session(file_id: FileId) -> Option<CopySession> {
    COPY_SESSIONS.with_borrow_mut(|sessions| {
        let index = sessions
            .iter()
            .rposition(|session| session.copy_file_id == file_id)?;
        Some(sessions.remove(index))
    })
}

fn put_session(session: CopySession) {
    COPY_SESSIONS.with_borrow_mut(|sessions| sessions.push(session));
}

pub struct IntentionInMacroUtil;

impl IntentionInMacroUtil {
    pub fn unwrap_editor(editor: &mut Editor) -> &mut Editor {
        editor.unwrap_editor()
    }

    pub fn is_mutable_expansion_file(file: &RsFile) -> bool {
        MUTABLE_EXPANSION_FILE_COPY.with_borrow(|current| {
            current.as_ref().is_some_and(|current| {
                current == file
                    || current
                        .file_id()
                        .is_some_and(|file_id| Some(file_id) == file.file_id())
            })
        })
    }

    fn with_mutable_expansion_file<T>(file: &RsFile, action: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                MUTABLE_EXPANSION_FILE_COPY.set(None);
            }
        }

        MUTABLE_EXPANSION_FILE_COPY.set(Some(file.clone()));
        let _reset = Reset;
        action()
    }

    /// Runs `f` with the context of the action running on the expansion copy `copy_file_id`.
    /// `None` if no action is running on it.
    pub fn with_expansion_copy_context<T>(
        copy_file_id: FileId,
        f: impl FnOnce(&mut RsIntentionInsideMacroExpansionContext) -> T,
    ) -> Option<T> {
        COPY_SESSIONS.with_borrow_mut(|sessions| {
            let session = sessions
                .iter_mut()
                .rfind(|session| session.copy_file_id == copy_file_id)?;
            Some(f(&mut session.context))
        })
    }

    /// Runs `action` with the editor of the expansion file of `expanded_element` whose caret is
    /// at `caret_offset`, treating the file as mutable.
    pub fn do_action_availability_check_inside_macro_expansion(
        db: &RoverDb,
        original_editor: &mut Editor,
        original_file: &RsFileBase,
        expanded_element: &AnyRsElement,
        caret_offset: TextSize,
        action: impl FnOnce(&mut Editor) -> bool,
    ) -> bool {
        let Some(RsFileBase::File(expansion_file)) = expanded_element.containing_file(db) else {
            return false;
        };
        let has_document = expansion_file
            .file_id()
            .is_some_and(|file_id| db.document(file_id).is_some());
        if !has_document {
            return false;
        }
        let placeholder = Editor::new(original_editor.file_id(), "");
        let editor = std::mem::replace(original_editor, placeholder);
        let Some(mut fake_editor) = RsIntentionInsideMacroExpansionEditor::new(
            db,
            expansion_file.clone(),
            original_file.clone(),
            editor,
            Some(caret_offset),
            None,
        ) else {
            return false;
        };
        let result =
            Self::with_mutable_expansion_file(&expansion_file, || action(&mut fake_editor.editor));
        if let Some(context) = fake_editor.editor.take_macro_expansion_context() {
            *original_editor = context.original_editor;
        }
        result
    }

    /// Runs `action` on the copy of the expansion file of `expanded_element` and applies the
    /// changes it makes to the macro call body in the original file. `action` receives the
    /// editor of the copy (if there is an original editor) and the element of the copy
    /// corresponding to `expanded_element`, and returns whether the changes should be applied.
    pub fn run_action_inside_macro_expansion_copy(
        db: &RoverDb,
        original_editor: Option<&mut Editor>,
        original_file: &RsFileBase,
        expanded_element: &AnyRsElement,
        action: impl FnOnce(Option<&mut Editor>, &AnyRsElement) -> bool,
    ) {
        let macro_calls: Vec<AnyRsPossibleMacroCall> = expanded_element
            .macro_call_expanded_from_sequence(db)
            .collect();
        let (Some(original_deepest_macro_call), Some(root_macro_call)) =
            (macro_calls.first(), macro_calls.last())
        else {
            return;
        };
        let is_preview = original_deepest_macro_call == root_macro_call && {
            let root_file = root_macro_call.containing_file(db);
            root_file.as_ref() != Some(original_file)
                && root_file == Some(original_file.original_file(db))
        };
        let deepest_macro_call = if is_preview {
            root_macro_call.find_preview_copy_if_needed(db)
        } else {
            original_deepest_macro_call.clone()
        };
        let Some(expansion) = original_deepest_macro_call.expansion(db) else {
            return;
        };
        let Some(root_macro_body_range) = root_macro_call.body_text_range(db) else {
            return;
        };
        let Some(deepest_macro_call_context) = deepest_macro_call
            .context_to_set_for_expansion(db)
            .and_then(AnyRsElement::from_psi_node)
        else {
            return;
        };
        let mut expansion_ranges = Vec::with_capacity(macro_calls.len());
        for call in macro_calls.iter().rev() {
            let Some(call_expansion) = call.expansion(db) else {
                return;
            };
            expansion_ranges.push(call_expansion.ranges(db));
        }
        let Some(ranges) = expansion_ranges
            .iter()
            .map(|ranges| (**ranges).clone())
            .reduce(|acc, range| acc.map_all(&range))
        else {
            return;
        };
        let ranges = MutableRangeMap::new(ranges.into_ranges());

        let Some(original_file_id) = original_file.as_file().and_then(RsFile::file_id) else {
            return;
        };
        let Some(copy) = create_expansion_copy(db, &expansion.file.text(db)) else {
            return;
        };
        let guard = CopyFileGuard {
            db,
            file_id: copy.file_id,
            path: copy.path,
        };
        let Some(copy_syntax) = db.rust_syntax(copy.file_id) else {
            return;
        };
        let Some(psi_file_copy) = RsFile::from_root(&copy_syntax) else {
            return;
        };
        psi_file_copy.set_forced_reduced_range_map(db, ranges.range_map());
        for child in psi_file_copy.children_of_type::<rover_core::macros::AnyRsExpandedElement>(db)
        {
            child.set_context(db, &deepest_macro_call_context);
            child.set_expanded_from(db, &deepest_macro_call);
        }
        let Some(document_copy) = db.document(guard.file_id) else {
            return;
        };

        let Some(expanded_element_copy) =
            PsiNode::<RsNode>::from_file_ptr(db, guard.file_id, expanded_element.psi().ptr())
                .and_then(|node| node.to_ast(db))
                .and_then(AnyRsElement::from_psi_node)
        else {
            return;
        };
        if psi_file_copy.file_id().is_none() {
            return;
        }

        let mut original_editor_slot = original_editor;
        let mut owned_editor = match original_editor_slot.as_deref_mut() {
            Some(editor) => {
                let placeholder = Editor::new(editor.file_id(), "");
                std::mem::replace(editor, placeholder)
            }
            None => match Editor::for_file(db, original_file_id) {
                Some(editor) => editor,
                None => return,
            },
        };
        let has_editor = original_editor_slot.is_some();
        let root_macro_body_marker = owned_editor.create_range_marker(root_macro_body_range);
        let context = RsIntentionInsideMacroExpansionContext::new(
            original_file.clone(),
            document_copy,
            ranges.range_map(),
            root_macro_body_marker,
        );
        let initial_mapped_offset = if has_editor {
            let body_start = root_macro_body_range.start();
            owned_editor
                .caret_offset()
                .checked_sub(body_start)
                .and_then(|offset| {
                    single(
                        ranges
                            .range_map()
                            .map_offset_from_call_body_to_expansion(offset.raw()),
                    )
                })
                .map(TextSize::new)
        } else {
            None
        };

        let mut editors = if has_editor {
            match RsIntentionInsideMacroExpansionEditor::new(
                db,
                psi_file_copy.clone(),
                original_file.clone(),
                owned_editor,
                initial_mapped_offset,
                None,
            ) {
                Some(editor) => OriginalEditor::Copy(editor),
                None => {
                    tracing::error!("the macro expansion copy has no document");
                    return;
                }
            }
        } else {
            OriginalEditor::Headless(owned_editor)
        };

        let synced_text = db
            .file_text(guard.file_id)
            .map(|text| text.to_string())
            .unwrap_or_default();
        put_session(CopySession {
            copy_file_id: guard.file_id,
            context,
            ranges,
            synced_text,
            initial_mapped_offset,
        });

        let action_result = Self::with_mutable_expansion_file(&psi_file_copy, || {
            let editor_copy = match &mut editors {
                OriginalEditor::Copy(editor) => Some(&mut editor.editor),
                OriginalEditor::Headless(_) => None,
            };
            action(editor_copy, &expanded_element_copy)
        });

        if let OriginalEditor::Copy(editor) = &mut editors {
            commit_editor(db, &mut editor.editor);
        }
        let mut session = take_session(guard.file_id);
        if let Some(session) = &mut session {
            sync_session(db, session, editors.original_mut());
        }

        let broken = session
            .as_ref()
            .is_none_or(|session| session.context.broken);
        if action_result && !broken {
            if let Some(session) = &mut session {
                let state = match &editors {
                    OriginalEditor::Copy(editor) => Some(CopyEditorState::of(&editor.editor)),
                    OriginalEditor::Headless(_) => None,
                };
                Self::finish_context(
                    db,
                    &mut session.context,
                    session.initial_mapped_offset,
                    state,
                    editors.original_mut(),
                );
            }
        }
        drop(session);
        drop(guard);

        let original = match editors {
            OriginalEditor::Copy(mut editor) => editor
                .editor
                .take_macro_expansion_context()
                .map(|context| context.original_editor),
            OriginalEditor::Headless(_) => None,
        };
        if let Some(original) = original {
            Self::restore_original_editor(&mut original_editor_slot, original);
        }

        if action_result && broken && !original_file.is_intention_preview_element(db) {
            if let Some(editor) = &mut original_editor_slot {
                editor.show_error_hint(RsBundle::message(
                    "hint.text.some.elements.that.action.going.to.change.exist.only.in.macro.expansion.so.cannot.be.changed.by.action",
                    &[],
                ));
            }
        }
    }

    fn restore_original_editor(slot: &mut Option<&mut Editor>, editor: Editor) {
        if let Some(slot) = slot {
            **slot = editor;
        }
    }

    fn apply_mapped_change(original_editor: &mut Editor, change: &TextChange) -> bool {
        match original_editor.replace_string(change.range, &change.new_text) {
            Ok(()) => true,
            Err(error) => {
                tracing::error!("cannot apply {change:?} to the original document: {error}");
                false
            }
        }
    }

    fn map_range_or_offset(ranges: &RangeMap, change: &TextChange) -> Option<TextRange> {
        if change.range.is_empty() {
            return ranges
                .map_offset_from_expansion_to_call_body(change.range.start().raw(), StickTo::Any)
                .map(|offset| TextRange::empty(TextSize::new(offset)));
        }
        single(ranges.map_text_range_from_expansion_to_call_body(change.range))
            .map(|mapped| mapped.src_range())
    }

    /// Finishes the action running on the expansion copy `editor_copy` is the editor of: commits
    /// the documents, maps the caret and the selection back to the original editor and marks the
    /// changed ranges to reformat. Does nothing if `editor_copy` is not such an editor.
    pub fn finish_action_in_macro_expansion_copy_editor(db: &RoverDb, editor_copy: &mut Editor) {
        if editor_copy.macro_expansion_context().is_none() {
            return;
        }
        commit_editor(db, editor_copy);
        let Some(mut session) = take_session(editor_copy.file_id()) else {
            return;
        };
        let state = CopyEditorState::of(editor_copy);
        if let Some(context) = editor_copy.macro_expansion_context_mut() {
            let original_editor = &mut context.original_editor;
            sync_session(db, &mut session, original_editor);
            Self::finish_context(
                db,
                &mut session.context,
                session.initial_mapped_offset,
                Some(state),
                original_editor,
            );
        }
        put_session(session);
    }

    pub fn finish_action_in_macro_expansion_copy_rs_intention_inside_macro_expansion_editor(
        db: &RoverDb,
        editor_copy: &mut RsIntentionInsideMacroExpansionEditor,
    ) {
        let Some(mut context) = editor_copy.context.take() else {
            return;
        };
        commit_editor(db, &mut editor_copy.editor);
        let state = CopyEditorState::of(&editor_copy.editor);
        Self::finish_context(
            db,
            &mut context,
            editor_copy.initial_mapped_offset,
            Some(state),
            editor_copy.original_editor_mut(),
        );
        editor_copy.context = Some(context);
    }

    fn finish_context(
        db: &RoverDb,
        mutable_context: &mut RsIntentionInsideMacroExpansionContext,
        initial_mapped_offset: Option<TextSize>,
        editor_copy: Option<CopyEditorState>,
        original_editor: &mut Editor,
    ) {
        if mutable_context.finished || mutable_context.broken {
            return;
        }
        mutable_context.finished = true;

        mutable_context.apply_changes_to_original_doc = false;
        commit_editor(db, original_editor);
        mutable_context.apply_changes_to_original_doc = true;

        if let Some(editor_copy) = editor_copy
            && let Some(macro_body_start) =
                mutable_context.root_macro_call_body_offset(original_editor)
        {
            let ranges = &mutable_context.range_map;
            if initial_mapped_offset.is_some_and(|initial| initial != editor_copy.caret)
                && let Some(back_mapped_offset) = ranges
                    .map_offset_from_expansion_to_call_body(editor_copy.caret.raw(), StickTo::Any)
            {
                original_editor
                    .move_caret_to_offset(macro_body_start + TextSize::new(back_mapped_offset));
            }

            if let Some(selection) = editor_copy.selection
                && let Some(back_mapped_range) =
                    single(ranges.map_text_range_from_expansion_to_call_body(selection))
                        .map(|mapped| mapped.src_range() + macro_body_start)
            {
                original_editor.set_selection(back_mapped_range.start(), back_mapped_range.end());
            }
        }

        if mutable_context.changed_ranges.is_empty() {
            return;
        }

        let original_file = mutable_context.original_file.clone();
        Self::mark_ranges_to_reformat(
            db,
            original_editor,
            &mutable_context.changed_ranges,
            &original_file,
        );
        mutable_context.changed_ranges.clear();
    }

    /// Reformats the whitespace around the changed ranges and between the leaves they cover.
    fn mark_ranges_to_reformat(
        db: &RoverDb,
        original_editor: &mut Editor,
        mapped_changes: &[RangeMarkerId],
        original_file: &RsFileBase,
    ) {
        let mut changed = Vec::with_capacity(mapped_changes.len());
        for &marker in mapped_changes {
            if let Some(range) = original_editor.marker_range(marker) {
                changed.push(range);
            }
            original_editor.dispose_range_marker(marker);
        }
        if changed.is_empty() {
            return;
        }
        let file_id = original_file
            .as_file()
            .and_then(RsFile::file_id)
            .unwrap_or_else(|| original_editor.file_id());
        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        if root.text_range().end() != TextSize::of(original_editor.text()) {
            return;
        }

        let mut ranges: Vec<TextRange> = changed
            .into_iter()
            .map(|range| {
                let starts_leaf = find_element_at(&root, range.start())
                    .filter(|leaf| leaf.text_range().start() == range.start());
                let prev_whitespace = starts_leaf
                    .and_then(|leaf| leaf.prev_token())
                    .filter(|prev| prev.kind() == SyntaxKind::WHITE_SPACE.raw());
                match prev_whitespace {
                    Some(whitespace) => {
                        TextRange::new(whitespace.text_range().start(), range.end())
                    }
                    None => range,
                }
            })
            .collect();
        ranges.sort_by_key(|range| range.start());

        let settings = CodeStyleSettings::new(
            CommonCodeStyleSettings::default(),
            RsCodeStyleSettings::default(),
        );
        let model = RsFormattingModelBuilder.create_model(&root, &settings);
        let edit = format_ranges(
            &*model,
            original_editor.text(),
            &ranges,
            settings.common_settings(),
        );
        if let Err(error) = original_editor.apply_edit(&edit) {
            tracing::error!("cannot reformat the changed ranges: {error}");
            return;
        }
        commit_editor(db, original_editor);
    }
}

struct ExpansionCopy {
    file_id: FileId,
    path: String,
}

/// Creates a file with `text` in the macro expansion file system.
fn create_expansion_copy(db: &RoverDb, text: &str) -> Option<ExpansionCopy> {
    let path = format!(
        "intention-copy/{}.rs",
        COPY_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let mut change = Change::new();
    change.write_macro_expansion(&path, text);
    if let Err(error) = db.apply_change(change) {
        tracing::error!("cannot create the macro expansion copy {path}: {error}");
        return None;
    }
    let file_id = db.macro_overlay().file_id(db.vfs(), &path)?;
    Some(ExpansionCopy { file_id, path })
}

fn commit_editor(db: &RoverDb, editor: &mut Editor) {
    if !editor.document().is_modified() {
        return;
    }
    if let Err(error) = editor.commit(db) {
        tracing::error!("cannot commit the document: {error}");
    }
}

fn single<T>(items: Vec<T>) -> Option<T> {
    let mut items = items.into_iter();
    let item = items.next()?;
    items.next().is_none().then_some(item)
}

/// Carries the changes made to the expansion copy since the last synchronization over to the
/// macro call body in the original document. A change that cannot be mapped to the macro call
/// breaks the session.
fn sync_session(db: &RoverDb, session: &mut CopySession, original_editor: &mut Editor) {
    let Some(text) = db.file_text(session.copy_file_id) else {
        return;
    };
    if *text == *session.synced_text {
        return;
    }
    let changes = text_changes(&session.synced_text, &text);
    session.synced_text = text.to_string();

    for change in changes.iter().rev() {
        let context = &mut session.context;
        let mapped_change = session
            .ranges
            .map_and_apply_change(change)
            .and_then(|mapped| {
                let body_start = context.root_macro_call_body_offset(original_editor)?;
                Some(mapped.shift_right(body_start))
            });

        if !context.apply_changes_to_original_doc || context.broken {
            continue;
        }
        let Some(mapped_change) = mapped_change else {
            context.broken = true;
            if is_unit_test_mode() {
                panic!(
                    "The action tried to modify unmappable range inside a macro expansion; \
                     the action should not have been available in such context"
                );
            }
            continue;
        };
        if !IntentionInMacroUtil::apply_mapped_change(original_editor, &mapped_change) {
            context.broken = true;
            continue;
        }
        commit_editor(db, original_editor);
        let changed_range = original_editor.create_range_marker(TextRange::at(
            mapped_change.range.start(),
            TextSize::of(&mapped_change.new_text),
        ));
        context.changed_ranges.push(changed_range);
    }
    session.context.range_map = session.ranges.range_map();
}

/// The cells of the table the token diff is computed with at most.
const MAX_DIFF_CELLS: usize = 1 << 22;

/// The changes turning `old` into `new`, in the order of their positions.
fn text_changes(old: &str, new: &str) -> Vec<TextChange> {
    let edit = text_diff(old, new);
    let mut changes = Vec::new();
    for indel in &edit {
        let base = usize::from(indel.delete.start());
        let old_text = &old[indel.delete];
        for hunk in token_hunks(old_text, &indel.insert) {
            let old_hunk = &old_text[hunk.old.clone()];
            let new_hunk = &indel.insert[hunk.new.clone()];
            let prefix = common_prefix_len(old_hunk, new_hunk);
            let suffix = common_suffix_len(&old_hunk[prefix..], &new_hunk[prefix..]);
            let old_range = hunk.old.start + prefix..hunk.old.end - suffix;
            let new_range = hunk.new.start + prefix..hunk.new.end - suffix;
            if old_range.is_empty() && new_range.is_empty() {
                continue;
            }
            changes.push(TextChange {
                range: TextRange::new(
                    TextSize::new((base + old_range.start) as u32),
                    TextSize::new((base + old_range.end) as u32),
                ),
                new_text: indel.insert[new_range].to_owned(),
            });
        }
    }
    changes
}

fn common_prefix_len(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

fn common_suffix_len(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

struct Hunk {
    old: Range<usize>,
    new: Range<usize>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum TokenClass {
    Word,
    Whitespace,
    Other,
}

fn token_class(c: char) -> TokenClass {
    if c.is_alphanumeric() || c == '_' {
        TokenClass::Word
    } else if c.is_whitespace() {
        TokenClass::Whitespace
    } else {
        TokenClass::Other
    }
}

/// Splits `text` into words, runs of whitespace and single other characters.
fn tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        let class = token_class(c);
        let mut end = index + c.len_utf8();
        if class != TokenClass::Other {
            while let Some(&(next_index, next)) = chars.peek() {
                if token_class(next) != class {
                    break;
                }
                end = next_index + next.len_utf8();
                chars.next();
            }
        }
        tokens.push(&text[start..end]);
        start = end;
    }
    tokens
}

fn token_offsets(tokens: &[&str]) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(tokens.len() + 1);
    let mut offset = 0;
    offsets.push(0);
    for token in tokens {
        offset += token.len();
        offsets.push(offset);
    }
    offsets
}

/// The ranges of `old` and `new` that differ, found by the longest common subsequence of their
/// tokens.
fn token_hunks(old: &str, new: &str) -> Vec<Hunk> {
    let a = tokens(old);
    let b = tokens(new);
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 || n.saturating_mul(m) > MAX_DIFF_CELLS {
        return vec![Hunk {
            old: 0..old.len(),
            new: 0..new.len(),
        }];
    }
    let a_offsets = token_offsets(&a);
    let b_offsets = token_offsets(&b);

    let width = m + 1;
    let mut lcs = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i * width + j] = if a[i] == b[j] {
                lcs[(i + 1) * width + j + 1] + 1
            } else {
                lcs[(i + 1) * width + j].max(lcs[i * width + j + 1])
            };
        }
    }

    let mut hunks = Vec::new();
    let (mut i, mut j) = (0, 0);
    let mut open: Option<(usize, usize)> = None;
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            if let Some((start_i, start_j)) = open.take() {
                hunks.push(Hunk {
                    old: a_offsets[start_i]..a_offsets[i],
                    new: b_offsets[start_j]..b_offsets[j],
                });
            }
            i += 1;
            j += 1;
        } else {
            open.get_or_insert((i, j));
            if j == m || (i < n && lcs[(i + 1) * width + j] >= lcs[i * width + j + 1]) {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    if let Some((start_i, start_j)) = open {
        hunks.push(Hunk {
            old: a_offsets[start_i]..a_offsets[n],
            new: b_offsets[start_j]..b_offsets[m],
        });
    }
    hunks
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TextChange {
    range: TextRange,
    new_text: String,
}

impl TextChange {
    fn shift_right(&self, delta: TextSize) -> TextChange {
        TextChange {
            range: self.range + delta,
            new_text: self.new_text.clone(),
        }
    }
}

/// The ranges of a [`RangeMap`] that follow the modifications of the macro expansion copy.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MutableRangeMap {
    ranges: Vec<MappedTextRange>,
}

impl MutableRangeMap {
    fn new(ranges: Vec<MappedTextRange>) -> MutableRangeMap {
        MutableRangeMap { ranges }
    }

    fn range_map(&self) -> RangeMap {
        RangeMap::new(self.ranges.clone())
    }

    fn map_and_apply_change(&mut self, change: &TextChange) -> Option<TextChange> {
        let mapped_range = IntentionInMacroUtil::map_range_or_offset(&self.range_map(), change)
            .filter(|range| range.len() == change.range.len());

        self.text_in_expansion_replaced(change.range, TextSize::of(&change.new_text).raw());
        mapped_range.map(|range| TextChange {
            range,
            new_text: change.new_text.clone(),
        })
    }

    fn text_in_expansion_replaced(&mut self, changed_range: TextRange, new_length: u32) {
        let changed_start = changed_range.start().raw();
        let changed_end = changed_range.end().raw();
        let length_delta = i64::from(new_length) - i64::from(changed_range.len().raw());
        self.ranges.retain_mut(|existing| {
            let existing_range = existing.dst_range();
            if changed_start >= existing_range.end().raw() {
                return true;
            }
            if changed_end <= existing_range.start().raw() {
                let shift = |offset: u32| {
                    u32::try_from(i64::from(offset) + length_delta)
                        .expect("range moved before the start")
                };
                existing.src_offset = shift(existing.src_offset);
                existing.dst_offset = shift(existing.dst_offset);
                return true;
            }
            if existing_range.contains_range(changed_range) {
                let new_length_for_range = i64::from(existing.length) + length_delta;
                return match u32::try_from(new_length_for_range) {
                    Ok(length) if length > 0 => {
                        existing.length = length;
                        true
                    }
                    _ => false,
                };
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_syntax::text_edit::TextEdit;

    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    fn change(start: u32, end: u32, text: &str) -> TextChange {
        TextChange {
            range: range(start, end),
            new_text: text.to_owned(),
        }
    }

    fn apply(old: &str, changes: &[TextChange]) -> String {
        let mut text = old.to_owned();
        for change in changes.iter().rev() {
            text.replace_range(
                usize::from(change.range.start())..usize::from(change.range.end()),
                &change.new_text,
            );
        }
        text
    }

    #[test]
    fn text_changes_split_distant_edits() {
        let old = "fn foo(a: u32) -> u32 { a }";
        let new = "fn bar(a: u32) -> u64 { a }";
        let changes = text_changes(old, new);
        assert_eq!(changes, [change(3, 6, "bar"), change(19, 21, "64")]);
        assert_eq!(apply(old, &changes), new);
    }

    #[test]
    fn text_changes_are_minimal() {
        assert_eq!(text_changes("a b", "a b"), []);
        assert_eq!(text_changes("foo()", "foo2()"), [change(3, 3, "2")]);
        assert_eq!(text_changes("a; c;", "a; b; c;"), [change(3, 3, "b; ")]);
        assert_eq!(text_changes("a; b; c;", "a; c;"), [change(3, 6, "")]);
        let changes = text_changes("let ё = 1;", "let ж = 2;");
        assert_eq!(apply("let ё = 1;", &changes), "let ж = 2;");
    }

    #[test]
    fn mutable_range_map_maps_and_shifts_changes() {
        let mut ranges = MutableRangeMap::new(vec![
            MappedTextRange::new(10, 0, 5),
            MappedTextRange::new(20, 8, 4),
        ]);
        assert_eq!(
            ranges.map_and_apply_change(&change(1, 3, "xy")),
            Some(change(11, 13, "xy"))
        );
        assert_eq!(
            ranges.map_and_apply_change(&change(10, 10, "ab")),
            Some(change(22, 22, "ab"))
        );
        assert_eq!(
            ranges.ranges,
            [
                MappedTextRange::new(10, 0, 5),
                MappedTextRange::new(20, 8, 6)
            ]
        );
        assert_eq!(ranges.map_and_apply_change(&change(5, 9, "")), None);
        assert_eq!(ranges.ranges, [MappedTextRange::new(10, 0, 5)]);
    }

    #[test]
    fn sync_carries_copy_changes_to_the_macro_call_body() {
        let db = RoverDb::new();
        let original = "m!(a b);\n";
        let original_path = VfsPath::new_memory("/main.rs");
        db.apply_change(
            Change::new()
                .set_file_text(original_path.clone(), original)
                .clone(),
        )
        .unwrap();
        let original_id = db.vfs().file_id(&original_path).unwrap();
        let copy_text = "struct a; struct b;";
        let copy = create_expansion_copy(&db, copy_text).unwrap();
        let guard = CopyFileGuard {
            db: &db,
            file_id: copy.file_id,
            path: copy.path,
        };

        let mut editor = Editor::for_file(&db, original_id).unwrap();
        let ranges = MutableRangeMap::new(vec![
            MappedTextRange::new(3, 7, 1),
            MappedTextRange::new(5, 17, 1),
        ]);
        let marker = editor.create_range_marker(range(0, 8));
        let context = RsIntentionInsideMacroExpansionContext::new(
            RsFileBase::from_file_id(&db, original_id).unwrap(),
            db.document(guard.file_id).unwrap(),
            ranges.range_map(),
            marker,
        );
        let mut session = CopySession {
            copy_file_id: guard.file_id,
            context,
            ranges,
            synced_text: copy_text.to_owned(),
            initial_mapped_offset: None,
        };

        let mut change = Change::new();
        change.edit_file(
            guard.file_id,
            TextEdit::from_indels(vec![
                rover_syntax::text_edit::Indel::replace(range(7, 8), "c".to_owned()),
                rover_syntax::text_edit::Indel::replace(range(17, 18), "d".to_owned()),
            ])
            .unwrap(),
        );
        db.apply_change(change).unwrap();
        sync_session(&db, &mut session, &mut editor);

        assert!(!session.context.broken);
        assert_eq!(editor.text(), "m!(c d);\n");
        assert_eq!(&*db.file_text(original_id).unwrap(), "m!(c d);\n");
        assert_eq!(session.context.changed_ranges.len(), 2);

        let mut change = Change::new();
        change.edit_file(guard.file_id, TextEdit::insert(TextSize::new(0), "pub "));
        db.apply_change(change).unwrap();
        sync_session(&db, &mut session, &mut editor);
        assert!(session.context.broken);
        assert_eq!(editor.text(), "m!(c d);\n");
    }
}
