//! A headless editor replacing IntelliJ's `Editor`: a document of one file with a caret, a
//! selection, range markers that follow modifications, error hints and the state of a running
//! inline template.

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::edit::{Document, text_diff};
use rover_db::{AppliedChange, ChangeError, RoverDb};
use rover_syntax::text_edit::{Indel, TextEdit, TextEditError};
use smol_str::SmolStr;

use crate::completion::ALL_COMPLETION_PROVIDERS;
use crate::framework::completion::{REPLACE_SELECT_CHAR, complete_basic, insert_lookup_element};

/// A handle to a [`RangeMarker`] owned by an [`Editor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RangeMarkerId(u32);

/// A text range that is updated on document modifications, IntelliJ's `RangeMarker`. A marker
/// becomes invalid when a modification removes the text around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeMarker {
    range: Option<TextRange>,
    pub greedy_to_left: bool,
    pub greedy_to_right: bool,
    /// Whether an empty marker moves after text inserted at its offset.
    pub sticking_to_right: bool,
}

impl RangeMarker {
    pub fn new(range: TextRange) -> RangeMarker {
        RangeMarker {
            range: Some(range),
            greedy_to_left: false,
            greedy_to_right: false,
            sticking_to_right: false,
        }
    }

    pub fn greedy(mut self, to_left: bool, to_right: bool) -> RangeMarker {
        self.greedy_to_left = to_left;
        self.greedy_to_right = to_right;
        self
    }

    pub fn is_valid(&self) -> bool {
        self.range.is_some()
    }

    pub fn range(&self) -> Option<TextRange> {
        self.range
    }

    /// Updates the marker on the replacement of `old_len` bytes at `offset` with `new_len` bytes.
    pub fn apply_change(&mut self, offset: TextSize, old_len: TextSize, new_len: TextSize) {
        if let Some(range) = self.range {
            self.range = apply_change(
                range,
                u32::from(offset),
                u32::from(old_len),
                u32::from(new_len),
                self.greedy_to_left,
                self.greedy_to_right,
                self.sticking_to_right,
            );
        }
    }
}

fn range_of(start: u32, end: u32) -> Option<TextRange> {
    TextRange::try_new(TextSize::new(start), TextSize::new(end))
}

fn apply_change(
    range: TextRange,
    offset: u32,
    old_len: u32,
    new_len: u32,
    greedy_to_left: bool,
    greedy_to_right: bool,
    sticking_to_right: bool,
) -> Option<TextRange> {
    let start = u32::from(range.start());
    let end = u32::from(range.end());
    let old_end = offset + old_len;
    if start == end {
        if offset < start && start < old_end {
            return None;
        }
        if offset == start && old_len == 0 {
            if greedy_to_right {
                return range_of(start, start + new_len);
            }
            if sticking_to_right {
                return range_of(start + new_len, start + new_len);
            }
        }
        if start > old_end || start == old_end && old_len > 0 {
            let moved = start + new_len - old_len;
            return range_of(moved, moved);
        }
        return range_of(start, start);
    }

    if offset > end || !greedy_to_right && end == offset {
        return Some(range);
    }
    if start > old_end || !greedy_to_left && start == old_end {
        return range_of(start + new_len - old_len, end + new_len - old_len);
    }
    if start <= offset && old_end <= end {
        return range_of(start, end + new_len - old_len);
    }
    if offset <= start && start <= old_end && old_end < end {
        return range_of(offset + new_len, end + new_len - old_len);
    }
    if start < offset && old_end >= end {
        return range_of(start, offset);
    }
    None
}

/// Where an error hint is shown relative to the caret, IntelliJ's `HintManager.PositionFlags`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HintPosition {
    Above,
    Under,
    Left,
    Right,
}

/// An error message shown to the user in the editor, IntelliJ's `HintManager.showErrorHint`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorHint {
    pub text: String,
    pub position: Option<HintPosition>,
}

/// The initial text of a template segment, IntelliJ's template `Expression`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateExpression {
    /// Keeps the current text of the segment.
    Original,
    /// Replaces the segment with constant text, IntelliJ's `ConstantNode`.
    Constant(String),
    /// Mirrors the text of another variable, IntelliJ's `VariableNode`.
    Variable(SmolStr),
    /// Starts empty and shows the lookup of a basic completion whenever the segment gets the
    /// focus, IntelliJ's `MacroCallNode(CompleteMacro())`.
    Complete,
}

/// One placeholder of an [`InlineTemplate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateSegment {
    pub range: TextRange,
    pub variable: SmolStr,
    pub expression: TemplateExpression,
    /// Whether the user stops at the segment while tabbing through the template. Segments
    /// mirroring other variables are never stops.
    pub always_stop_at: bool,
}

/// A template run in place over existing text of the document, the result of IntelliJ's
/// `TemplateBuilderImpl.buildInlineTemplate`. Stops are visited in the order of the segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineTemplate {
    /// The text the template covers; the caret moves to its end when the template finishes.
    pub range: TextRange,
    pub segments: Vec<TemplateSegment>,
}

/// How a template session ended, IntelliJ's `TemplateResultListener.TemplateResult`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TemplateResult {
    Canceled,
    Finished,
    BrokenOff,
}

pub type TemplateListener = Box<dyn FnOnce(TemplateResult) + Send>;

/// Work on the code done once a template is finished, like the `runInline { ... }` callbacks of
/// IntelliJ-Rust. It runs on the next [`Editor::commit`], when the tree reflects the values the
/// user entered.
pub type TemplateFinishAction = Box<dyn FnOnce(&RoverDb, &mut Editor) + Send>;

struct ActiveSegment {
    marker: RangeMarkerId,
    variable: SmolStr,
    mirror_of: Option<SmolStr>,
    is_stop: bool,
    completes: bool,
}

/// The completion lookup shown for the variable being edited, as `CompleteMacro` shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TemplateLookup {
    Hidden,
    /// Completion runs on the next commit.
    Requested,
    /// The lookup shows the items matching the typed prefix; it is refreshed on every commit.
    Shown,
    /// Tab chose the selected item, which is inserted on the next commit.
    ItemChosen,
}

/// The state of a running inline template, IntelliJ's `TemplateState`.
pub struct TemplateState {
    segments: Vec<ActiveSegment>,
    stops: Vec<usize>,
    current_stop: usize,
    end: RangeMarkerId,
    move_caret_to_end: bool,
    lookup: TemplateLookup,
    listeners: Vec<TemplateListener>,
    finish_actions: Vec<TemplateFinishAction>,
}

impl TemplateState {
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// The variable of the segment the user is currently editing.
    pub fn current_variable(&self) -> &SmolStr {
        &self.segments[self.stops[self.current_stop]].variable
    }

    pub fn is_last_stop(&self) -> bool {
        self.current_stop + 1 == self.stops.len()
    }
}

/// The original file and editor of an editor that operates on a copy of a macro expansion,
/// IntelliJ-Rust's `RsIntentionInsideMacroExpansionEditor`.
pub struct MacroExpansionEditorContext {
    pub original_file: RsFileBase,
    pub original_editor: Editor,
}

/// The host of the text an [`Editor`] edits when the text is a doctest injected into the
/// documentation comment of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InjectionHost {
    pub file_id: FileId,
    pub range: TextRange,
}

/// A headless editor of one document.
pub struct Editor {
    document: Document,
    markers: Vec<Option<RangeMarker>>,
    free_markers: Vec<u32>,
    caret: RangeMarkerId,
    selection: Option<RangeMarkerId>,
    template: Option<TemplateState>,
    pending_finish_actions: Vec<TemplateFinishAction>,
    error_hints: Vec<ErrorHint>,
    macro_expansion: Option<Box<MacroExpansionEditorContext>>,
    injection_host: Option<InjectionHost>,
}

impl Editor {
    pub fn new(file_id: FileId, text: impl Into<String>) -> Editor {
        Editor::from_document(Document::new(file_id, text))
    }

    pub fn from_document(document: Document) -> Editor {
        let mut editor = Editor {
            document,
            markers: Vec::new(),
            free_markers: Vec::new(),
            caret: RangeMarkerId(0),
            selection: None,
            template: None,
            pending_finish_actions: Vec::new(),
            error_hints: Vec::new(),
            macro_expansion: None,
            injection_host: None,
        };
        editor.caret = editor.create_range_marker(TextRange::empty(TextSize::ZERO));
        editor
    }

    /// An editor of the current text of `file_id`.
    pub fn for_file(db: &RoverDb, file_id: FileId) -> Option<Editor> {
        db.document(file_id).map(Editor::from_document)
    }

    /// An editor of a copy of a macro expansion, standing for `original_editor` of
    /// `original_file`.
    pub fn new_inside_macro_expansion(
        document: Document,
        original_file: RsFileBase,
        original_editor: Editor,
    ) -> Editor {
        let mut editor = Editor::from_document(document);
        editor.macro_expansion = Some(Box::new(MacroExpansionEditorContext {
            original_file,
            original_editor,
        }));
        editor
    }

    /// An editor of the text of a doctest injected into `host`. It is not backed by a file:
    /// [`Editor::commit`] keeps the modifications as pending, to be applied to the host.
    pub fn new_injected(host: InjectionHost, text: impl Into<String>) -> Editor {
        let mut editor = Editor::new(FileId(u32::MAX), text);
        editor.injection_host = Some(host);
        editor
    }

    /// The host of the text if this editor edits an injected doctest.
    pub fn injection_host(&self) -> Option<InjectionHost> {
        self.injection_host
    }

    pub fn file_id(&self) -> FileId {
        self.document.file_id()
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn text(&self) -> &str {
        self.document.text()
    }

    pub fn macro_expansion_context(&self) -> Option<&MacroExpansionEditorContext> {
        self.macro_expansion.as_deref()
    }

    pub fn macro_expansion_context_mut(&mut self) -> Option<&mut MacroExpansionEditorContext> {
        self.macro_expansion.as_deref_mut()
    }

    /// Ends the macro expansion session of this editor, returning the original editor.
    pub fn take_macro_expansion_context(&mut self) -> Option<MacroExpansionEditorContext> {
        self.macro_expansion.take().map(|context| *context)
    }

    /// The editor of the original file if this editor operates on a macro expansion copy,
    /// otherwise this editor, IntelliJ-Rust's `IntentionInMacroUtil.unwrapEditor`.
    pub fn unwrap_editor(&mut self) -> &mut Editor {
        if self.macro_expansion.is_some() {
            let context = self.macro_expansion.as_deref_mut().unwrap();
            return context.original_editor.unwrap_editor();
        }
        self
    }

    pub fn create_range_marker(&mut self, range: TextRange) -> RangeMarkerId {
        self.add_range_marker(RangeMarker::new(range))
    }

    pub fn add_range_marker(&mut self, marker: RangeMarker) -> RangeMarkerId {
        match self.free_markers.pop() {
            Some(index) => {
                self.markers[index as usize] = Some(marker);
                RangeMarkerId(index)
            }
            None => {
                let index = u32::try_from(self.markers.len()).expect("too many range markers");
                self.markers.push(Some(marker));
                RangeMarkerId(index)
            }
        }
    }

    pub fn range_marker(&self, id: RangeMarkerId) -> Option<&RangeMarker> {
        self.markers.get(id.0 as usize)?.as_ref()
    }

    /// The current range of a marker, `None` if it is disposed or invalidated.
    pub fn marker_range(&self, id: RangeMarkerId) -> Option<TextRange> {
        self.range_marker(id)?.range()
    }

    pub fn dispose_range_marker(&mut self, id: RangeMarkerId) {
        if id == self.caret {
            return;
        }
        if let Some(slot) = self.markers.get_mut(id.0 as usize)
            && slot.take().is_some()
        {
            self.free_markers.push(id.0);
        }
    }

    pub fn caret_offset(&self) -> TextSize {
        self.marker_range(self.caret)
            .map_or(TextSize::ZERO, |range| range.start())
    }

    pub fn move_caret_to_offset(&mut self, offset: TextSize) {
        let offset = offset.min(self.document.len());
        self.markers[self.caret.0 as usize] = Some(RangeMarker::new(TextRange::empty(offset)));
    }

    /// Moves the caret by `shift` characters, IntelliJ's
    /// `EditorModificationUtil.moveCaretRelatively` (counting bytes of the document).
    pub fn move_caret_relatively(&mut self, shift: i64) {
        let offset = i64::from(u32::from(self.caret_offset())) + shift;
        let offset = offset.clamp(0, i64::from(u32::from(self.document.len())));
        self.move_caret_to_offset(TextSize::new(offset as u32));
    }

    /// The offsets of all carets in document order, IntelliJ's `caretModel.allCarets`: the
    /// primary caret and the secondary ones, which the owner of the editor keeps as empty range
    /// markers of the editor.
    pub fn all_caret_offsets(&self) -> Vec<TextSize> {
        let is_own_marker = |id: RangeMarkerId| {
            Some(id) == self.selection
                || self.template.as_ref().is_some_and(|template| {
                    template.end == id || template.segments.iter().any(|it| it.marker == id)
                })
        };
        let mut offsets: Vec<TextSize> = self
            .markers
            .iter()
            .enumerate()
            .filter(|&(index, _)| !is_own_marker(RangeMarkerId(index as u32)))
            .filter_map(|(_, marker)| marker.as_ref()?.range())
            .filter(|range| range.is_empty())
            .map(|range| range.start())
            .collect();
        offsets.sort_unstable();
        offsets.dedup();
        offsets
    }

    pub fn selection_range(&self) -> Option<TextRange> {
        self.selection
            .and_then(|id| self.marker_range(id))
            .filter(|range| !range.is_empty())
    }

    pub fn has_selection(&self) -> bool {
        self.selection_range().is_some()
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection_range().map(|range| &self.text()[range])
    }

    pub fn set_selection(&mut self, start: TextSize, end: TextSize) {
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let len = self.document.len();
        let range = TextRange::new(start.min(len), end.min(len));
        self.remove_selection();
        self.selection = Some(self.create_range_marker(range));
    }

    pub fn remove_selection(&mut self) {
        if let Some(id) = self.selection.take() {
            self.dispose_range_marker(id);
        }
    }

    pub fn error_hints(&self) -> &[ErrorHint] {
        &self.error_hints
    }

    pub fn add_error_hint(&mut self, hint: ErrorHint) {
        self.error_hints.push(hint);
    }

    pub fn insert_string(&mut self, offset: TextSize, text: &str) -> Result<(), TextEditError> {
        self.apply_edit(&TextEdit::insert(offset, text))
    }

    pub fn delete_string(&mut self, range: TextRange) -> Result<(), TextEditError> {
        self.apply_edit(&TextEdit::delete(range))
    }

    pub fn replace_string(&mut self, range: TextRange, text: &str) -> Result<(), TextEditError> {
        self.apply_edit(&TextEdit::replace(range, text))
    }

    /// Applies an edit of the current text, moving the caret, the selection and all markers.
    ///
    /// The caret follows IntelliJ's `CaretImpl`: when the text around it is replaced it goes to
    /// the end of the new text at most, and whitespace without line breaks inserted at the caret
    /// after whitespace (the indent added by formatting) puts it after the insertion.
    pub fn apply_edit(&mut self, edit: &TextEdit) -> Result<(), TextEditError> {
        if edit.is_empty() {
            return Ok(());
        }
        self.document.apply_edit(edit)?;
        let len_delta = |indel: &Indel| {
            i64::from(u32::from(TextSize::of(&indel.insert)))
                - i64::from(u32::from(indel.delete.len()))
        };
        let mut shift_before: i64 = edit.iter().map(len_delta).sum();
        for indel in edit.iter().rev() {
            shift_before -= len_delta(indel);
            let offset = indel.delete.start();
            let old_len = indel.delete.len();
            let new_len = TextSize::of(&indel.insert);
            let old_caret = self.markers[self.caret.0 as usize]
                .and_then(|marker| marker.range)
                .map(TextRange::start);
            for marker in self.markers.iter_mut().flatten() {
                marker.apply_change(offset, old_len, new_len);
            }
            let new_caret = match self.markers[self.caret.0 as usize].and_then(|it| it.range) {
                None => old_caret.map_or(offset, |old| old.min(offset + new_len)),
                Some(range)
                    if old_len == TextSize::ZERO
                        && old_caret == Some(offset)
                        && self.shifts_caret_over_whitespace(
                            offset,
                            shift_before,
                            &indel.insert,
                        ) =>
                {
                    range.start() + new_len
                }
                Some(_) => continue,
            };
            self.markers[self.caret.0 as usize] =
                Some(RangeMarker::new(TextRange::empty(new_caret)));
        }
        Ok(())
    }

    /// Whether `inserted` at `offset` of the text before the edit, whose earlier changes moved
    /// the offset by `shift`, is whitespace the caret moves over, IntelliJ's
    /// `CaretImpl.PositionMarker.needToShiftWhiteSpaces`.
    fn shifts_caret_over_whitespace(&self, offset: TextSize, shift: i64, inserted: &str) -> bool {
        let offset = (i64::from(u32::from(offset)) + shift) as usize;
        offset > 0
            && !inserted.is_empty()
            && inserted
                .chars()
                .all(|c| c.is_whitespace() && c != '\n' && c != '\r')
            && self.text()[..offset]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
    }

    /// Replaces the document with the current text of its file in `db`, e.g. after a
    /// transaction committed edits of the file, moving the caret and markers along. The document
    /// counts as unmodified afterwards.
    pub fn sync_with_db(&mut self, db: &RoverDb) {
        self.sync_with_db_after_edit(db, None);
    }

    /// Like [`Editor::sync_with_db`], where `edit` is the edit of the current text that produced
    /// the text in `db`, if known. The caret and markers follow `edit` rather than a diff of the
    /// two texts, which can place a deletion differently.
    pub fn sync_with_db_after_edit(&mut self, db: &RoverDb, edit: Option<&TextEdit>) {
        let Some(text) = db.file_text(self.file_id()) else {
            return;
        };
        if *text != *self.text() {
            let edit = edit
                .filter(|edit| edit.try_apply(self.text()).is_ok_and(|new| *new == *text))
                .and_then(|edit| trim_unchanged_text(self.text(), edit))
                .unwrap_or_else(|| text_diff(self.text(), &text));
            self.apply_edit(&edit)
                .expect("invariant: an edit of the current text applies to it");
        }
        self.take_pending_edit();
    }

    /// Makes the editor edit `file_id`, the file its file was moved to, keeping the text, caret
    /// and markers like IntelliJ's editors follow a moved `VirtualFile`. Uncommitted
    /// modifications of the document are dropped.
    pub fn follow_moved_file(&mut self, file_id: FileId) {
        self.document = Document::new(file_id, self.document.text());
    }

    /// Commits the modifications of the document to its file.
    pub fn commit(&mut self, db: &RoverDb) -> Result<AppliedChange, ChangeError> {
        if self.injection_host.is_some() {
            return Ok(AppliedChange::default());
        }
        let applied = db.commit_document(&self.document)?;
        self.take_pending_edit();
        self.update_template_lookup(db);
        self.run_pending_finish_actions(db);
        Ok(applied)
    }

    /// Shows or refreshes the completion lookup of the running template, hiding it when no item
    /// matches, or inserts the item chosen in it with Tab (`Lookup.REPLACE_SELECT_CHAR`).
    fn update_template_lookup(&mut self, db: &RoverDb) {
        let Some(state) = &mut self.template else {
            return;
        };
        let lookup = std::mem::replace(&mut state.lookup, TemplateLookup::Hidden);
        if lookup == TemplateLookup::Hidden {
            return;
        }
        let Some(completion) = complete_basic(db, self, &ALL_COMPLETION_PROVIDERS, 1)
            .filter(|completion| !completion.results.is_empty())
        else {
            return;
        };
        if lookup != TemplateLookup::ItemChosen {
            if let Some(state) = &mut self.template {
                state.lookup = TemplateLookup::Shown;
            }
            return;
        }
        let item = &completion.results[0].element;
        if let Err(err) =
            insert_lookup_element(db, self, item, completion.prefix_start, REPLACE_SELECT_CHAR)
        {
            tracing::warn!(
                "cannot insert the lookup item `{}`: {err}",
                item.lookup_string()
            );
        }
        if let Err(err) = self.commit(db) {
            tracing::warn!("cannot commit the inserted lookup item: {err}");
        }
    }

    /// Runs the [`TemplateFinishAction`]s of the templates finished since the last commit.
    fn run_pending_finish_actions(&mut self, db: &RoverDb) {
        while !self.pending_finish_actions.is_empty() {
            for action in std::mem::take(&mut self.pending_finish_actions) {
                action(db, self);
            }
        }
    }

    /// The modifications of the document since it was loaded or last committed; the document
    /// counts as unmodified afterwards.
    pub fn take_pending_edit(&mut self) -> TextEdit {
        let edit = self.document.pending_edit().clone();
        self.document = Document::new(self.file_id(), self.document.text());
        edit
    }

    /// Types `text` at the caret replacing the selection, as if the user typed it. Inside a
    /// running template the dependent segments follow the edited one.
    pub fn type_text(&mut self, text: &str) -> Result<(), TextEditError> {
        let range = self
            .selection_range()
            .unwrap_or_else(|| TextRange::empty(self.caret_offset()));
        self.remove_selection();
        self.replace_string(range, text)?;
        self.move_caret_to_offset(range.start() + TextSize::of(text));
        self.update_template_mirrors()
    }

    pub fn template_state(&self) -> Option<&TemplateState> {
        self.template.as_ref()
    }

    /// Starts `template`, replacing the text of its segments with their initial values and
    /// selecting the first stop. A template without stops finishes immediately.
    pub fn run_template(
        &mut self,
        template: InlineTemplate,
        listeners: Vec<TemplateListener>,
    ) -> Result<(), TextEditError> {
        self.start_template(template, listeners, Vec::new(), true)
    }

    /// Like [`Editor::run_template`] for IntelliJ's inline templates, which leave the caret
    /// where the last edit put it when they finish instead of moving it to the end of the
    /// template.
    pub fn run_inline_template(
        &mut self,
        template: InlineTemplate,
        listeners: Vec<TemplateListener>,
    ) -> Result<(), TextEditError> {
        self.start_template(template, listeners, Vec::new(), false)
    }

    /// Like [`Editor::run_inline_template`], running `finish_actions` once the template is
    /// finished.
    pub fn run_inline_template_with_finish_actions(
        &mut self,
        template: InlineTemplate,
        listeners: Vec<TemplateListener>,
        finish_actions: Vec<TemplateFinishAction>,
    ) -> Result<(), TextEditError> {
        self.start_template(template, listeners, finish_actions, false)
    }

    fn start_template(
        &mut self,
        template: InlineTemplate,
        listeners: Vec<TemplateListener>,
        finish_actions: Vec<TemplateFinishAction>,
        move_caret_to_end: bool,
    ) -> Result<(), TextEditError> {
        if self.template.is_some() {
            self.finish_template(TemplateResult::BrokenOff);
        }
        let mut builder = TextEdit::builder();
        for segment in &template.segments {
            let text = match &segment.expression {
                TemplateExpression::Constant(text) => text.as_str(),
                TemplateExpression::Complete => "",
                TemplateExpression::Original | TemplateExpression::Variable(_) => continue,
            };
            if self.text()[segment.range] != *text {
                builder.replace(segment.range, text.to_owned());
            }
        }
        let initial = builder.finish()?;
        let end = self.create_range_marker(TextRange::empty(template.range.end()));
        let mut segments = Vec::with_capacity(template.segments.len());
        for segment in &template.segments {
            let marker = self.add_range_marker(RangeMarker::new(segment.range).greedy(true, true));
            let mirror_of = match &segment.expression {
                TemplateExpression::Variable(name) if *name != segment.variable => {
                    Some(name.clone())
                }
                _ => None,
            };
            segments.push(ActiveSegment {
                marker,
                variable: segment.variable.clone(),
                is_stop: segment.always_stop_at && mirror_of.is_none(),
                mirror_of,
                completes: segment.expression == TemplateExpression::Complete,
            });
        }
        let stops = (0..segments.len())
            .filter(|&i| segments[i].is_stop)
            .collect();
        self.template = Some(TemplateState {
            segments,
            stops,
            current_stop: 0,
            end,
            move_caret_to_end,
            lookup: TemplateLookup::Hidden,
            listeners,
            finish_actions,
        });
        if let Err(err) = self
            .apply_edit(&initial)
            .and_then(|()| self.update_template_mirrors())
        {
            self.finish_template(TemplateResult::BrokenOff);
            return Err(err);
        }
        if self
            .template
            .as_ref()
            .is_some_and(|state| state.stops.is_empty())
        {
            self.finish_template(TemplateResult::Finished);
        } else {
            self.select_current_stop();
        }
        Ok(())
    }

    /// Moves to the next stop of the running template, finishing it after the last one. While
    /// the lookup of a completed variable is shown, Tab chooses its selected item instead; like
    /// `TemplateState.considerNextTabOnLookupItemSelected`, which runs later, that leaves the
    /// next Tab to move on.
    pub fn template_next_tab(&mut self) {
        let Some(state) = &mut self.template else {
            return;
        };
        if state.lookup == TemplateLookup::Shown {
            state.lookup = TemplateLookup::ItemChosen;
        } else if state.is_last_stop() {
            self.finish_template(TemplateResult::Finished);
        } else {
            state.current_stop += 1;
            self.select_current_stop();
        }
    }

    /// Moves to the previous stop of the running template.
    pub fn template_previous_tab(&mut self) {
        let Some(state) = &mut self.template else {
            return;
        };
        if state.current_stop > 0 {
            state.current_stop -= 1;
            self.select_current_stop();
        }
    }

    /// Ends the running template, notifying its listeners.
    pub fn finish_template(&mut self, result: TemplateResult) {
        let Some(state) = self.template.take() else {
            return;
        };
        if result == TemplateResult::Finished {
            self.remove_selection();
            if state.move_caret_to_end
                && let Some(end) = self.marker_range(state.end)
            {
                self.move_caret_to_offset(end.end());
            }
        }
        self.dispose_range_marker(state.end);
        for segment in &state.segments {
            self.dispose_range_marker(segment.marker);
        }
        for listener in state.listeners {
            listener(result);
        }
        if result == TemplateResult::Finished {
            self.pending_finish_actions.extend(state.finish_actions);
        }
    }

    /// The ranges of the variable being edited and of the segments mirroring it, the ranges an
    /// LSP client edits together.
    pub fn template_linked_ranges(&self) -> Vec<TextRange> {
        let Some(state) = &self.template else {
            return Vec::new();
        };
        let current = state.current_variable();
        state
            .segments
            .iter()
            .filter(|segment| {
                segment.variable == *current || segment.mirror_of.as_ref() == Some(current)
            })
            .filter_map(|segment| self.marker_range(segment.marker))
            .collect()
    }

    /// The current text of a template variable.
    pub fn template_variable_value(&self, variable: &str) -> Option<&str> {
        let state = self.template.as_ref()?;
        let segment = state
            .segments
            .iter()
            .find(|segment| segment.variable == variable && segment.mirror_of.is_none())?;
        let range = self.marker_range(segment.marker)?;
        Some(&self.text()[range])
    }

    fn select_current_stop(&mut self) {
        let Some(state) = &mut self.template else {
            return;
        };
        let segment = &state.segments[state.stops[state.current_stop]];
        let marker = segment.marker;
        state.lookup = if segment.completes {
            TemplateLookup::Requested
        } else {
            TemplateLookup::Hidden
        };
        if let Some(range) = self.marker_range(marker) {
            self.set_selection(range.start(), range.end());
            self.move_caret_to_offset(range.end());
        }
    }

    fn update_template_mirrors(&mut self) -> Result<(), TextEditError> {
        let Some(state) = &self.template else {
            return Ok(());
        };
        let mut builder = TextEdit::builder();
        for segment in &state.segments {
            let Some(source) = &segment.mirror_of else {
                continue;
            };
            let Some(value) = state
                .segments
                .iter()
                .find(|it| it.variable == *source && it.mirror_of.is_none())
                .and_then(|it| self.marker_range(it.marker))
            else {
                continue;
            };
            let Some(range) = self.marker_range(segment.marker) else {
                continue;
            };
            if self.text()[range] != self.text()[value] {
                builder.replace(range, self.text()[value].to_owned());
            }
        }
        let edit = builder.finish()?;
        self.apply_edit(&edit)
    }
}

/// `edit` of `text` with the text each replacement keeps unchanged at its start and end left
/// out, as IntelliJ's `DocumentImpl.replaceString` does, so that markers there stay put.
fn trim_unchanged_text(text: &str, edit: &TextEdit) -> Option<TextEdit> {
    let indels = edit
        .iter()
        .flat_map(|indel| {
            let start = indel.delete.start();
            text_diff(&text[indel.delete], &indel.insert)
                .into_indels()
                .into_iter()
                .map(move |trimmed| Indel::replace(trimmed.delete + start, trimmed.insert))
        })
        .collect();
    TextEdit::from_indels(indels).ok()
}
