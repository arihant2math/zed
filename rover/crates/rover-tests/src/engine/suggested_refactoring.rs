//! Suggested refactorings, IntelliJ's `SuggestedRefactoringChangeListener`,
//! `SuggestedRefactoringChangeCollector`, `SuggestedRefactoringIntentionContributor` and
//! `performSuggestedRefactoring`: the edits of a test are replayed to track the signature of the
//! declaration they change, the refactoring detected for the tracked state is offered as an
//! intention and performed on demand.

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::RsNamedElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::text_diff;
use rover_ide::framework::suggested_refactoring::{
    Effect, ErrorLevel, NewParameterValue, ParameterId, Signature, SignaturePresentationBuilder,
    SuggestedChangeSignatureData, SuggestedRefactoringData, SuggestedRefactoringState,
    SuggestedRefactoringSupport, SuggestedRenameData, TextFragment, anchor_by_offset,
};
use rover_ide::framework::{ActionContext, Editor, RangeMarker, RangeMarkerId};
use rover_ide::refactoring::RenameTarget;
use rover_ide::refactoring::suggested::{
    RsSignaturePresentationBuilder, RsSuggestedRefactoringSupport,
};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_test_harness::hooks::{HookError, HookResult, SuggestedSignatureChange};
use rover_test_harness::suggested_refactoring::{
    change_signature_intention_text, rename_intention_text,
};
use rustc_hash::{FxHashMap, FxHashSet};

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

fn commit(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

/// The text of the suggested refactoring intention available at the caret after the edits that
/// turned the texts of `history` into the text of `editor`.
pub fn suggested_refactoring(
    db: &RoverDb,
    editor: &Editor,
    history: &[String],
) -> HookResult<Option<String>> {
    let Some(state) = tracked_state(db, editor, history) else {
        return Ok(None);
    };
    intention(db, editor, state)
}

/// The signature change of the suggested change signature refactoring, with its presentation.
pub fn suggested_signature_change(
    db: &RoverDb,
    editor: &Editor,
    history: &[String],
) -> HookResult<SuggestedSignatureChange> {
    let state = tracked_state(db, editor, history)
        .ok_or_else(|| failed("no declaration signature is tracked"))?;
    let availability = state.refactoring_support.availability();
    let state = availability.refine_signatures_with_resolve(db, state);
    let Some(SuggestedRefactoringData::ChangeSignature(data)) =
        availability.detect_available_refactoring(db, &state)
    else {
        return Err(failed(
            "the suggested refactoring is not a change signature",
        ));
    };
    let (old_presentation, new_presentation) =
        build_signature_change_presentation(&data.old_signature, &data.new_signature);
    Ok(SuggestedSignatureChange {
        error_level: state.error_level,
        old_signature: state.old_signature,
        new_signature: state.new_signature,
        old_presentation,
        new_presentation,
    })
}

/// Invokes the suggested refactoring intention: performs the rename or change signature
/// detected for the tracked declaration. `new_parameter_values` are the expressions of the
/// parameters a change signature adds, by index.
pub fn perform_suggested_refactoring(
    db: &RoverDb,
    editor: &mut Editor,
    history: &[String],
    new_parameter_values: Option<&[String]>,
) -> HookResult<()> {
    commit(db, editor)?;
    let Some(state) = tracked_state(db, editor, history)
        .filter(|state| state.error_level == ErrorLevel::NoErrors)
    else {
        return Ok(());
    };
    let support = state.refactoring_support.clone();
    let availability = support.availability();
    let state = availability.refine_signatures_with_resolve(db, state);
    if state.error_level != ErrorLevel::NoErrors || state.old_signature == state.new_signature {
        return Ok(());
    }
    let Some(declaration) = support.state_changes().find_declaration(db, &state.anchor) else {
        return Ok(());
    };
    if declaration.file_id() != Some(editor.file_id()) {
        return Ok(());
    }
    match availability.detect_available_refactoring(db, &state) {
        Some(SuggestedRefactoringData::Rename(data)) => {
            perform_rename(db, editor, &*support, &data)
        }
        Some(SuggestedRefactoringData::ChangeSignature(data)) => {
            let values = new_parameter_values_of(&data, new_parameter_values);
            perform_change_signature(db, editor, &*support, data, &values)
        }
        None => Ok(()),
    }
}

/// The signature editing tracked by `SuggestedRefactoringChangeListener` with the state of
/// `SuggestedRefactoringChangeCollector`.
struct Tracking {
    signature_marker: RangeMarker,
    imports_marker: Option<RangeMarker>,
    state: Option<SuggestedRefactoringState>,
}

impl Tracking {
    fn is_valid(&self) -> bool {
        self.signature_marker.is_valid()
            && self
                .imports_marker
                .as_ref()
                .is_none_or(RangeMarker::is_valid)
    }

    /// Whether a change of `text` outside the signature (and imports) aborts the tracking.
    fn should_abort(&self, text: &str, change: TextRange, inserted: &str) -> bool {
        if !self.is_valid() {
            return true;
        }
        let Some(signature_range) = self.signature_marker.range() else {
            return true;
        };
        let imports_range = self.imports_marker.as_ref().and_then(RangeMarker::range);
        if !signature_range.contains_range(change)
            && imports_range.is_none_or(|range| !range.contains_range(change))
        {
            return !change.substring(text).trim().is_empty() || !inserted.trim().is_empty();
        }
        false
    }

    fn apply_change(&mut self, change: TextRange, new_len: TextSize) {
        let (offset, old_len) = (change.start(), change.len());
        self.signature_marker.apply_change(offset, old_len, new_len);
        if let Some(marker) = &mut self.imports_marker {
            marker.apply_change(offset, old_len, new_len);
        }
        if let Some(state) = &mut self.state {
            for marker in &mut state.parameter_markers {
                marker.range_marker.apply_change(offset, old_len, new_len);
            }
        }
    }
}

/// The state of the declaration whose signature the edits changed. The edits from the texts of
/// `history` to the text of `editor` are made in one command: the tracking starts at the first
/// of them, and the signature is updated whenever the document is committed, after each edit.
fn tracked_state(
    db: &RoverDb,
    editor: &Editor,
    history: &[String],
) -> Option<SuggestedRefactoringState> {
    let support: Arc<dyn SuggestedRefactoringSupport> = Arc::new(RsSuggestedRefactoringSupport);
    let texts: Vec<&str> = history
        .iter()
        .map(String::as_str)
        .chain([editor.text()])
        .collect();
    let changes: Vec<(&str, &str, TextRange, String)> = texts
        .windows(2)
        .filter_map(|texts| {
            let [before, after] = *texts else {
                unreachable!("windows of two texts")
            };
            let indel = text_diff(before, after).into_indels().pop()?;
            Some((before, after, indel.delete, indel.insert))
        })
        .collect();

    let mut tracking: Option<Tracking> = None;
    for (index, (before, after, change, inserted)) in changes.iter().enumerate() {
        if tracking
            .as_ref()
            .is_some_and(|it| it.should_abort(before, *change, inserted))
        {
            tracking = None;
        }
        if index == 0 {
            tracking = start_tracking(db, &support, before, *change);
        }
        let Some(mut it) = tracking.take() else {
            continue;
        };
        it.apply_change(*change, TextSize::of(inserted.as_str()));
        if !it.is_valid() {
            continue;
        }
        let file = if index + 1 == changes.len() {
            RsFileBase::from_file_id(db, editor.file_id())?
        } else {
            RsFileBase::File(RsPsiFactory.create_file(after))
        };
        let watched = it.signature_marker.range()?;
        it.state = match signature_update(db, &*support, &file, after, watched) {
            SignatureUpdate::Reset => continue,
            SignatureUpdate::Inconsistent => it
                .state
                .map(|state| state.with_error_level(ErrorLevel::Inconsistent)),
            SignatureUpdate::Next(anchor) => it
                .state
                .map(|state| support.state_changes().update_state(db, &state, &anchor)),
        };
        tracking = Some(it);
    }
    tracking?.state
}

/// `processBeforeFirstChangeWithPsiAndDocumentInSync`: starts tracking the signature of the
/// declaration `change` of `text` is in (or next to, for an insertion).
fn start_tracking(
    db: &RoverDb,
    support: &Arc<dyn SuggestedRefactoringSupport>,
    text: &str,
    change: TextRange,
) -> Option<Tracking> {
    let file = RsFileBase::File(RsPsiFactory.create_file(text));
    let anchor_in_signature = |offset: TextSize| {
        let anchor = anchor_by_offset(&**support, db, &file, offset)?;
        let signature_range = support.signature_range(db, &anchor)?;
        signature_range.contains(offset).then_some(anchor)
    };

    let truncated_change = strip_whitespace(change, text);
    let offset = truncated_change.start();
    let mut anchor = anchor_in_signature(offset);
    if anchor.is_none() && change.is_empty() {
        let whitespace = extend(TextRange::empty(offset), text, char::is_whitespace);
        anchor = previous_char_offset(text, whitespace.start())
            .and_then(anchor_in_signature)
            .or_else(|| {
                (whitespace.end() > offset)
                    .then(|| anchor_in_signature(whitespace.end()))
                    .flatten()
            });
    }
    let anchor = anchor?;
    if support.has_syntax_error(db, &anchor) {
        return None;
    }

    let signature_range = support.signature_range(db, &anchor)?;
    let signature_marker =
        RangeMarker::new(signature_range.cover(truncated_change)).greedy(true, true);
    let imports_marker = support
        .imports_range(db, &file)
        .map(|range| RangeMarker::new(range).greedy(true, true));
    Some(Tracking {
        signature_marker,
        imports_marker,
        state: create_initial_state(db, support, &file, text, &anchor),
    })
}

/// `SuggestedRefactoringStateChanges.createInitialState`.
fn create_initial_state(
    db: &RoverDb,
    support: &Arc<dyn SuggestedRefactoringSupport>,
    file: &RsFileBase,
    text: &str,
    anchor: &PsiNode<RsNode>,
) -> Option<SuggestedRefactoringState> {
    let state_changes = support.state_changes();
    let signature = state_changes.signature(db, anchor, None)?;
    let signature_range = support.signature_range(db, anchor)?;
    Some(SuggestedRefactoringState {
        anchor: anchor.clone(),
        refactoring_support: support.clone(),
        error_level: ErrorLevel::NoErrors,
        old_declaration_text: signature_range.substring(text).to_owned(),
        old_imports_text: support.imports_range(db, file).map(|range| {
            extend(range, text, char::is_whitespace)
                .substring(text)
                .to_owned()
        }),
        parameter_markers: state_changes.parameter_markers(db, anchor, &signature),
        old_signature: signature.clone(),
        new_signature: signature,
        disappeared_parameters: FxHashMap::default(),
    })
}

enum SignatureUpdate {
    Reset,
    Inconsistent,
    Next(PsiNode<RsNode>),
}

/// `computeSignatureUpdate`: the anchor whose signature is the `watched` range of the committed
/// `file` with text `text`.
fn signature_update(
    db: &RoverDb,
    support: &dyn SuggestedRefactoringSupport,
    file: &RsFileBase,
    text: &str,
    watched: TextRange,
) -> SignatureUpdate {
    let stripped = strip_whitespace(watched, text);
    let anchor = anchor_by_offset(support, db, file, stripped.start());
    let signature_range = anchor
        .as_ref()
        .and_then(|anchor| support.signature_range(db, anchor));
    match (anchor, signature_range) {
        (Some(anchor), Some(signature_range))
            if stripped == strip_whitespace(signature_range, text) =>
        {
            SignatureUpdate::Next(anchor)
        }
        (_, signature_range) => {
            let extended = extend(watched, text, char::is_whitespace);
            let range = signature_range.map_or(extended, |range| range.cover(extended));
            if has_error_element_in_range(&file.syntax(db), range) {
                SignatureUpdate::Inconsistent
            } else {
                SignatureUpdate::Reset
            }
        }
    }
}

/// `SuggestedRefactoringIntentionContributor.suggestRefactoringIntention`.
fn intention(
    db: &RoverDb,
    editor: &Editor,
    state: SuggestedRefactoringState,
) -> HookResult<Option<String>> {
    if state.anchor.file_id() != Some(editor.file_id())
        || state.error_level == ErrorLevel::Inconsistent
    {
        return Ok(None);
    }
    let support = state.refactoring_support.clone();
    let availability = support.availability();
    if availability.should_suppress_refactoring_for_declaration(db, &state)
        || state.error_level != ErrorLevel::NoErrors
    {
        return Ok(None);
    }
    let state = availability.refine_signatures_with_resolve(db, state);
    if state.error_level == ErrorLevel::SyntaxError || state.old_signature == state.new_signature {
        return Ok(None);
    }
    let Some(data) = availability.detect_available_refactoring(db, &state) else {
        return Ok(None);
    };
    let range = match &data {
        SuggestedRefactoringData::Rename(data) => support.name_range(db, &data.declaration),
        SuggestedRefactoringData::ChangeSignature(_) => support
            .signature_range(db, &state.anchor)
            .map(|range| extend(range, editor.text(), |c| c == ' ' || c == '\t')),
    }
    .ok_or_else(|| failed("the suggested refactoring has no availability range"))?;
    if !range.contains_inclusive(editor.caret_offset()) {
        return Ok(None);
    }
    intention_text(db, &data).map(Some)
}

fn intention_text(db: &RoverDb, data: &SuggestedRefactoringData) -> HookResult<String> {
    Ok(match data {
        SuggestedRefactoringData::Rename(data) => {
            rename_intention_text(&data.old_name, &new_name(db, data)?)
        }
        SuggestedRefactoringData::ChangeSignature(data) => {
            change_signature_intention_text(&data.name_of_stuff_to_update)
        }
    })
}

/// `SuggestedRenameData.newName`: the current name of the declaration.
fn new_name(db: &RoverDb, data: &SuggestedRenameData) -> HookResult<String> {
    AnyRsNamedElement::from_psi_node(data.declaration.clone())
        .and_then(|it| it.name(db))
        .map(String::from)
        .ok_or_else(|| failed("the renamed declaration has no name"))
}

/// `anchorOffset`: the start of the name of `declaration`.
fn anchor_offset(
    db: &RoverDb,
    support: &dyn SuggestedRefactoringSupport,
    declaration: &PsiNode<RsNode>,
) -> TextSize {
    support
        .name_range(db, declaration)
        .map_or_else(|| declaration.text_range().start(), TextRange::start)
}

fn offset_after(base: TextSize, relative: i64, text: &str) -> TextSize {
    let offset = (i64::from(u32::from(base)) + relative).clamp(0, text.len() as i64);
    TextSize::new(offset as u32)
}

/// `performRename`: restores the old name of the declaration and renames it with its usages
/// to the new name.
fn perform_rename(
    db: &RoverDb,
    editor: &mut Editor,
    support: &dyn SuggestedRefactoringSupport,
    data: &SuggestedRenameData,
) -> HookResult<()> {
    let new_name = new_name(db, data)?;
    let anchor_offset = anchor_offset(db, support, &data.declaration);
    let relative_caret_offset =
        i64::from(u32::from(editor.caret_offset())) - i64::from(u32::from(anchor_offset));
    let marker = editor.create_range_marker(TextRange::empty(anchor_offset));

    let named = AnyRsNamedElement::from_psi_node(data.declaration.clone())
        .ok_or_else(|| failed("the renamed declaration is not a named element"))?;
    let mut syntax_editor = SyntaxEditor::new(root(&data.declaration.syntax(db)));
    named.set_name(db, &mut syntax_editor, &data.old_name);
    let mut ctx = ActionContext::new(db).with_editor(editor);
    ctx.add_syntax_edit(syntax_editor)
        .and_then(|()| ctx.commit())
        .map_err(|error| failed(format!("cannot restore the old name: {error}")))?;
    drop(ctx);

    let declaration = declaration_at_marker(db, editor, support, marker)
        .ok_or_else(|| failed("the renamed declaration disappeared"))?;
    let target = AnyRsElement::from_psi_node(declaration)
        .ok_or_else(|| failed("the renamed declaration is not a Rust element"))?;
    super::editing::rename(
        db,
        Some(editor),
        RenameTarget::Element(target),
        &new_name,
        false,
    )?;

    if let Some(range) = editor.marker_range(marker) {
        let offset = offset_after(range.start(), relative_caret_offset, editor.text());
        editor.move_caret_to_offset(offset);
    }
    editor.dispose_range_marker(marker);
    Ok(())
}

/// The declaration whose name starts at the empty range `marker`.
fn declaration_at_marker(
    db: &RoverDb,
    editor: &Editor,
    support: &dyn SuggestedRefactoringSupport,
    marker: RangeMarkerId,
) -> Option<PsiNode<RsNode>> {
    let offset = editor.marker_range(marker)?.start();
    let file = RsFileBase::from_file_id(db, editor.file_id())?;
    let anchor = anchor_by_offset(support, db, &file, offset)?;
    support.state_changes().find_declaration(db, &anchor)
}

/// The values of the parameters added by the change signature `data`: `values` by index, no
/// value without them.
fn new_parameter_values_of(
    data: &SuggestedChangeSignatureData,
    values: Option<&[String]>,
) -> Vec<NewParameterValue> {
    data.new_signature
        .parameters
        .iter()
        .filter(|parameter| data.old_signature.parameter_by_id(parameter.id).is_none())
        .enumerate()
        .map(
            |(index, _)| match values.and_then(|values| values.get(index)) {
                Some(value) => NewParameterValue::Expression(
                    PsiNode::new(RsPsiFactory.create_expression(value)).upcast(),
                ),
                None => NewParameterValue::None,
            },
        )
        .collect()
}

/// `performChangeSignature`: restores the old signature, changes it to the new one with the
/// usages and puts the edited signature text back.
fn perform_change_signature(
    db: &RoverDb,
    editor: &mut Editor,
    support: &dyn SuggestedRefactoringSupport,
    data: SuggestedChangeSignatureData,
    new_parameter_values: &[NewParameterValue],
) -> HookResult<()> {
    let execution = support.execution();
    let prepared_data = execution.prepare_change_signature(db, &data);
    let file_id = editor.file_id();
    let relative_caret_offset = i64::from(u32::from(editor.caret_offset()))
        - i64::from(u32::from(anchor_offset(db, support, &data.declaration)));
    let anchor_locator = NodeLocator::new(db, &data.anchor);
    let declaration_locator = NodeLocator::new(db, &data.declaration);

    let restore = restore_initial_state(db, editor, support, &data)?;
    let data = SuggestedChangeSignatureData {
        anchor: anchor_locator.find(db, file_id)?,
        declaration: declaration_locator.find(db, file_id)?,
        ..data
    };
    execution.perform_change_signature(db, &data, new_parameter_values, prepared_data.as_deref());
    editor.sync_with_db(db);

    let anchor = anchor_locator.find(db, file_id)?;
    restore.restore_new_signature(db, editor, support, &anchor)?;

    let anchor = anchor_locator.find(db, file_id)?;
    let declaration = declaration_locator.find(db, file_id)?;
    let declaration_offset = anchor_offset(db, support, &declaration);
    let offset = if anchor != declaration {
        declaration_offset
    } else {
        offset_after(declaration_offset, relative_caret_offset, editor.text())
    };
    editor.move_caret_to_offset(offset);
    Ok(())
}

/// The edited signature and imports texts replaced by their old texts.
struct EditedSignature {
    signature_text: String,
    imports_text: Option<String>,
}

/// `SuggestedChangeSignatureData.restoreInitialState`.
fn restore_initial_state(
    db: &RoverDb,
    editor: &mut Editor,
    support: &dyn SuggestedRefactoringSupport,
    data: &SuggestedChangeSignatureData,
) -> HookResult<EditedSignature> {
    let file = file_of(db, editor)?;
    let signature_range = support
        .signature_range(db, &data.anchor)
        .ok_or_else(|| failed("the changed declaration has no signature"))?;
    let imports_range = support
        .imports_range(db, &file)
        .map(|range| extend(range, editor.text(), char::is_whitespace));
    let signature_text = signature_range.substring(editor.text()).to_owned();
    let imports_text = imports_range
        .map(|range| range.substring(editor.text()).to_owned())
        .filter(|text| data.old_imports_text.as_ref() != Some(text));

    replace(editor, signature_range, &data.old_declaration_text)?;
    if let (Some(range), Some(_), Some(old_imports_text)) =
        (imports_range, &imports_text, &data.old_imports_text)
    {
        replace(editor, range, old_imports_text)?;
    }
    commit(db, editor)?;
    Ok(EditedSignature {
        signature_text,
        imports_text,
    })
}

impl EditedSignature {
    fn restore_new_signature(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        support: &dyn SuggestedRefactoringSupport,
        anchor: &PsiNode<RsNode>,
    ) -> HookResult<()> {
        let signature_range = support
            .signature_range(db, anchor)
            .ok_or_else(|| failed("the changed declaration has no signature"))?;
        replace(editor, signature_range, &self.signature_text)?;
        if let Some(imports_text) = &self.imports_text {
            commit(db, editor)?;
            let file = file_of(db, editor)?;
            let imports_range = support
                .imports_range(db, &file)
                .ok_or_else(|| failed("the file has no imports"))?;
            let imports_range = extend(imports_range, editor.text(), char::is_whitespace);
            replace(editor, imports_range, imports_text)?;
        }
        commit(db, editor)
    }
}

fn replace(editor: &mut Editor, range: TextRange, text: &str) -> HookResult<()> {
    editor
        .replace_string(range, text)
        .map_err(|error| failed(format!("cannot edit the document: {error}")))
}

fn file_of(db: &RoverDb, editor: &Editor) -> HookResult<RsFileBase> {
    RsFileBase::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))
}

fn root(node: &SyntaxNode) -> SyntaxNode {
    node.ancestors().last().unwrap_or_else(|| node.clone())
}

/// Finds a node again after edits that keep the nodes of its kind, like the smart pointers of
/// the change signature data: the node is the `index`-th node of its kind in the file.
struct NodeLocator {
    kind: SyntaxKind,
    index: Option<usize>,
}

impl NodeLocator {
    fn new(db: &RoverDb, node: &PsiNode<RsNode>) -> NodeLocator {
        let syntax = node.syntax(db);
        let index = root(&syntax)
            .descendants()
            .filter(|it| it.kind() == syntax.kind())
            .position(|it| it == syntax);
        NodeLocator {
            kind: node.kind(),
            index,
        }
    }

    fn find(&self, db: &RoverDb, file_id: FileId) -> HookResult<PsiNode<RsNode>> {
        let file =
            RsFileBase::from_file_id(db, file_id).ok_or_else(|| failed("not a Rust file"))?;
        self.index
            .and_then(|index| {
                file.syntax(db)
                    .descendants()
                    .filter(|it| it.kind() == self.kind.raw())
                    .nth(index)
            })
            .and_then(|node| PsiNode::from_file_ptr(db, file_id, SyntaxNodePtr::new(&node)))
            .ok_or_else(|| failed("the changed declaration disappeared"))
    }
}

/// `TextRange.stripWhitespace`.
fn strip_whitespace(range: TextRange, text: &str) -> TextRange {
    let slice = range.substring(text);
    let start = range.start() + TextSize::of(&slice[..slice.len() - slice.trim_start().len()]);
    TextRange::at(start, TextSize::of(slice.trim()))
}

/// `TextRange.extend`: `range` grown over the adjacent characters matching `predicate`.
fn extend(range: TextRange, text: &str, predicate: impl Fn(char) -> bool + Copy) -> TextRange {
    let before = &text[..usize::from(range.start())];
    let after = &text[usize::from(range.end())..];
    TextRange::new(
        TextSize::of(before.trim_end_matches(predicate)),
        range.end()
            + TextSize::of(&after[..after.len() - after.trim_start_matches(predicate).len()]),
    )
}

fn previous_char_offset(text: &str, offset: TextSize) -> Option<TextSize> {
    let c = text[..usize::from(offset)].chars().next_back()?;
    Some(offset - TextSize::of(c.encode_utf8(&mut [0; 4]) as &str))
}

/// `PsiFile.hasErrorElementInRange`: whether an error element overlaps `range`, contains it or
/// is an empty error element inside it.
fn has_error_element_in_range(root: &SyntaxNode, range: TextRange) -> bool {
    root.descendants()
        .filter(|node| node.kind() == SyntaxKind::ERROR.raw())
        .any(|node| {
            let error_range = node.text_range();
            if error_range.is_empty() {
                range.contains_inclusive(error_range.start())
            } else {
                error_range.intersects_strict(range) || error_range.contains_range(range)
            }
        })
}

/// `SuggestedRefactoringUI.buildSignatureChangePresentation` for Rust signatures.
fn build_signature_change_presentation(
    old_signature: &Signature,
    new_signature: &Signature,
) -> (Vec<TextFragment>, Vec<TextFragment>) {
    let mut old_builder =
        RsSignaturePresentationBuilder::new(old_signature.clone(), new_signature.clone(), true);
    old_builder.build_presentation();
    let mut new_builder =
        RsSignaturePresentationBuilder::new(new_signature.clone(), old_signature.clone(), false);
    new_builder.build_presentation();
    improve_presentation(old_builder.result().to_vec(), new_builder.result().to_vec())
}

fn connection_id(fragment: &TextFragment) -> Option<ParameterId> {
    match fragment {
        TextFragment::Leaf { connection_id, .. } | TextFragment::Group { connection_id, .. } => {
            *connection_id
        }
        TextFragment::LineBreak { .. } => None,
    }
}

fn effect(fragment: &TextFragment) -> Effect {
    match fragment {
        TextFragment::Leaf { effect, .. } | TextFragment::Group { effect, .. } => *effect,
        TextFragment::LineBreak { .. } => Effect::None,
    }
}

fn with_connection_id(mut fragment: TextFragment, id: Option<ParameterId>) -> TextFragment {
    match &mut fragment {
        TextFragment::Leaf { connection_id, .. } | TextFragment::Group { connection_id, .. } => {
            *connection_id = id;
        }
        TextFragment::LineBreak { .. } => panic!("a line break has no connection"),
    }
    fragment
}

fn with_effect(mut fragment: TextFragment, new_effect: Effect) -> TextFragment {
    match &mut fragment {
        TextFragment::Leaf { effect, .. } | TextFragment::Group { effect, .. } => {
            *effect = new_effect;
        }
        TextFragment::LineBreak { .. } => panic!("a line break has no effect"),
    }
    fragment
}

fn any_self_or_descendants(
    fragment: &TextFragment,
    predicate: &dyn Fn(&TextFragment) -> bool,
) -> bool {
    predicate(fragment)
        || match fragment {
            TextFragment::Group { children, .. } => children
                .iter()
                .any(|child| any_self_or_descendants(child, predicate)),
            _ => false,
        }
}

fn has_modifications(fragment: &TextFragment) -> bool {
    any_self_or_descendants(fragment, &|it| effect(it) != Effect::None)
}

/// `SignatureChangePresentationModel.checkCorrectness`.
fn check_correctness(old_signature: &[TextFragment], new_signature: &[TextFragment]) {
    for fragment in old_signature.iter().chain(new_signature) {
        if let TextFragment::Group { children, .. } = fragment {
            assert!(
                !children
                    .iter()
                    .any(|child| any_self_or_descendants(child, &|it| connection_id(it).is_some())),
                "Connections supported only for top-level fragments"
            );
        }
        if connection_id(fragment).is_some() {
            assert!(
                matches!(
                    effect(fragment),
                    Effect::None | Effect::Modified | Effect::Moved
                ),
                "Incorrect effect for fragment with connection: {:?}",
                effect(fragment)
            );
        }
    }
    let connection_ids = |fragments: &[TextFragment]| {
        let mut ids = FxHashSet::default();
        for id in fragments.iter().filter_map(connection_id) {
            assert!(ids.insert(id), "Duplicate connectionId: {id:?}");
        }
        ids
    };
    assert!(
        connection_ids(old_signature) == connection_ids(new_signature),
        "Mismatching set of connectionId's for oldSignature and newSignature"
    );
}

/// `SignatureChangePresentationModel.improvePresentation`.
fn improve_presentation(
    old_signature: Vec<TextFragment>,
    new_signature: Vec<TextFragment>,
) -> (Vec<TextFragment>, Vec<TextFragment>) {
    check_correctness(&old_signature, &new_signature);
    for fragment in old_signature.iter().chain(&new_signature) {
        assert!(
            !any_self_or_descendants(fragment, &|it| effect(it) == Effect::Moved),
            "Don't use Effect.Moved, it's generated automatically by improvePresentation()"
        );
    }

    let (old_signature, new_signature) = drop_redundant_connections(old_signature, new_signature);
    let add_moved_effect = |fragment: TextFragment| {
        if connection_id(&fragment).is_some() && effect(&fragment) == Effect::None {
            with_effect(fragment, Effect::Moved)
        } else {
            fragment
        }
    };
    let old_signature: Vec<_> = old_signature.into_iter().map(add_moved_effect).collect();
    let new_signature: Vec<_> = new_signature.into_iter().map(add_moved_effect).collect();
    let (old_signature, new_signature) =
        drop_obvious_single_connection(old_signature, new_signature);

    check_correctness(&old_signature, &new_signature);
    (old_signature, new_signature)
}

fn drop_connections(
    fragments: Vec<TextFragment>,
    drop: impl Fn(ParameterId) -> bool,
) -> Vec<TextFragment> {
    fragments
        .into_iter()
        .map(|fragment| match connection_id(&fragment) {
            Some(id) if drop(id) => with_connection_id(fragment, None),
            _ => fragment,
        })
        .collect()
}

/// Shows the longest increasing subsequence of the connected fragments as not moved.
fn drop_redundant_connections(
    old_signature: Vec<TextFragment>,
    new_signature: Vec<TextFragment>,
) -> (Vec<TextFragment>, Vec<TextFragment>) {
    let ids_with_modifications: FxHashSet<ParameterId> = old_signature
        .iter()
        .chain(&new_signature)
        .filter(|it| has_modifications(it))
        .filter_map(connection_id)
        .collect();
    let id_to_old_index: FxHashMap<ParameterId, usize> = old_signature
        .iter()
        .enumerate()
        .filter_map(|(index, fragment)| Some((connection_id(fragment)?, index)))
        .collect();
    let new_ids: Vec<ParameterId> = new_signature.iter().filter_map(connection_id).collect();

    // Fragments with modifications weigh a bit less, it's better to show them as moved.
    let normal_weight = 1.0;
    let modified_weight = 1.0 - 1.0 / (new_ids.len() + 1) as f64;
    let weight = |old_index: usize| {
        let id = connection_id(&old_signature[old_index]).expect("a connected fragment");
        if ids_with_modifications.contains(&id) {
            modified_weight
        } else {
            normal_weight
        }
    };
    let old_indices: Vec<usize> = new_ids.iter().map(|id| id_to_old_index[id]).collect();
    let dropped: FxHashSet<ParameterId> =
        maximum_weight_increasing_subsequence(&old_indices, weight)
            .into_iter()
            .map(|index| new_ids[index])
            .collect();

    (
        drop_connections(old_signature, |id| dropped.contains(&id)),
        drop_connections(new_signature, |id| dropped.contains(&id)),
    )
}

/// A single moved parameter is not shown as moved if nothing else is modified.
fn drop_obvious_single_connection(
    old_signature: Vec<TextFragment>,
    new_signature: Vec<TextFragment>,
) -> (Vec<TextFragment>, Vec<TextFragment>) {
    let ids: Vec<ParameterId> = old_signature.iter().filter_map(connection_id).collect();
    let [single] = ids[..] else {
        return (old_signature, new_signature);
    };
    let has_modifications_outside = |fragments: &[TextFragment]| {
        fragments
            .iter()
            .filter(|it| connection_id(it) != Some(single))
            .any(has_modifications)
    };
    if has_modifications_outside(&old_signature) || has_modifications_outside(&new_signature) {
        return (old_signature, new_signature);
    }
    (
        drop_connections(old_signature, |_| true),
        drop_connections(new_signature, |_| true),
    )
}

/// `findMaximumWeightIncreasingSubsequence`: the indices of the increasing subsequence of `list`
/// with the maximum sum of `weight` of its elements.
fn maximum_weight_increasing_subsequence(
    list: &[usize],
    weight: impl Fn(usize) -> f64,
) -> Vec<usize> {
    match list.len() {
        0 => return Vec::new(),
        1 => return vec![0],
        _ => {}
    }
    // `last_but_one[i]`: the index of the last but one element of the maximum weight
    // subsequence ending at `i`, `None` if it has a single element.
    let mut last_but_one: Vec<Option<usize>> = vec![None; list.len()];
    let mut subsequence_weight = vec![0.0; list.len()];
    for i in 0..list.len() {
        let element_weight = weight(list[i]);
        assert!(element_weight > 0.0);
        subsequence_weight[i] = element_weight;
        for j in 0..i {
            if list[i] > list[j] && subsequence_weight[i] - element_weight < subsequence_weight[j] {
                last_but_one[i] = Some(j);
                subsequence_weight[i] = subsequence_weight[j] + element_weight;
            }
        }
    }
    let mut index = (0..list.len()).fold(0, |best, it| {
        if subsequence_weight[it] > subsequence_weight[best] {
            it
        } else {
            best
        }
    });
    let mut result = vec![index];
    while let Some(previous) = last_but_one[index] {
        result.push(previous);
        index = previous;
    }
    result.reverse();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maximum_weight_increasing_subsequences() {
        assert_eq!(
            maximum_weight_increasing_subsequence(&[], |_| 1.0),
            Vec::<usize>::new()
        );
        assert_eq!(maximum_weight_increasing_subsequence(&[3], |_| 1.0), [0]);
        assert_eq!(
            maximum_weight_increasing_subsequence(&[1, 0, 2], |_| 1.0),
            [0, 2]
        );
        assert_eq!(
            maximum_weight_increasing_subsequence(&[1, 0, 2], |it| if it == 1 { 0.5 } else { 1.0 }),
            [1, 2]
        );
    }

    #[test]
    fn whitespace_ranges() {
        let text = "fn foo( a: u32 ) {}";
        let range = TextRange::new(TextSize::new(7), TextSize::new(15));
        assert_eq!(
            strip_whitespace(range, text),
            TextRange::new(TextSize::new(8), TextSize::new(14))
        );
        assert_eq!(
            extend(
                TextRange::empty(TextSize::new(8)),
                text,
                char::is_whitespace
            ),
            TextRange::new(TextSize::new(7), TextSize::new(8))
        );
        assert_eq!(
            previous_char_offset(text, TextSize::new(1)),
            Some(TextSize::new(0))
        );
        assert_eq!(previous_char_offset(text, TextSize::new(0)), None);
    }

    #[test]
    fn moved_parameters() {
        let [a, b] = [ParameterId::fresh(), ParameterId::fresh()];
        let group = |id| TextFragment::Group {
            children: vec![TextFragment::leaf("x")],
            effect: Effect::None,
            connection_id: Some(id),
        };
        let (old, new) = improve_presentation(vec![group(a), group(b)], vec![group(b), group(a)]);
        assert_eq!(old.iter().filter_map(connection_id).count(), 0);
        assert_eq!(new.iter().filter_map(connection_id).count(), 0);
        assert_eq!(
            old.iter().map(effect).collect::<Vec<_>>(),
            [Effect::Moved, Effect::None]
        );

        let removed = TextFragment::Group {
            children: vec![TextFragment::leaf("y")],
            effect: Effect::Removed,
            connection_id: None,
        };
        let (old, new) =
            improve_presentation(vec![group(a), group(b), removed], vec![group(b), group(a)]);
        assert_eq!(
            old.iter().map(effect).collect::<Vec<_>>(),
            [Effect::Moved, Effect::None, Effect::Removed]
        );
        assert_eq!(
            new.iter().map(effect).collect::<Vec<_>>(),
            [Effect::None, Effect::Moved]
        );
        assert_eq!(connection_id(&old[0]), Some(a));
    }
}
