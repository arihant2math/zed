//! Editing actions sent to the client as edits: join lines, move statement, surround with,
//! smart enter, paste transformations and the playground.

use rover_base::notifications::{Notification, NotificationSink};
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_db::edit::{WorkspaceEdit, text_diff};
use rover_ide::actions::RsMoveLeftRightHandler;
use rover_ide::actions::ShareInPlaygroundAction;
use rover_ide::actions::mover::ALL_STATEMENT_UP_DOWN_MOVERS;
use rover_ide::actions::mover::rs_line_mover::{LineRange, MoveInfo};
use rover_ide::actions::share_in_playground_action::{Context, ShareInPlaygroundUi};
use rover_ide::formatter::code_style_manager::adjust_line_indent;
use rover_ide::framework::{
    ActionContext, Editor, FilePosition, FileRange, SurroundDescriptor, find_element_at,
};
use rover_ide::hints::type_::RsExpressionTypeProvider;
use rover_ide::surround_with::expression::RsExpressionSurroundDescriptor;
use rover_ide::surround_with::statement::RsStatementsSurroundDescriptor;
use rover_ide::typing::assist::RsSmartEnterProcessor;
use rover_ide::typing::paste::CopyPastePostProcessor;
use rover_ide::typing::paste::{
    PotentialJsonTransferableData, RsConvertJsonToStructCopyPasteProcessor, StoredPreference,
    convert_json_to_struct_preference, set_convert_json_to_struct_preference,
};
use rover_syntax::generated::nodes::RsPatBinding;
use rustc_hash::FxHashSet;

use crate::engine::actions::editor_at;
use crate::engine::analysis::target_elements;
use crate::engine::{guarded, join_lines, navigation};
use crate::handlers::{ExpressionTypeEntry, PlaygroundCode, SourceChange};
use crate::protocol::{MoveDirection, PasteKind, PasteMode, Surrounder, SurrounderCategory};
use crate::sandbox::Sandbox;

type EditResult<T> = Result<T, String>;

fn failed(message: impl std::fmt::Display) -> String {
    message.to_string()
}

fn commit_editor(db: &RoverDb, editor: &mut Editor) -> EditResult<()> {
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

fn rs_file_base(db: &RoverDb, editor: &Editor) -> EditResult<RsFileBase> {
    RsFileBase::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))
}

/// The change from `original` to the text of `editor`, with the selection, or the caret, of
/// the editor in the edited text.
fn editor_change(original: &str, editor: &Editor) -> Option<SourceChange> {
    let file_id = editor.file_id();
    let mut edit = WorkspaceEdit::new();
    let text_edit = text_diff(original, editor.text());
    if !text_edit.is_empty() {
        edit.add_text_edit(file_id, text_edit).ok()?;
    }
    let range = editor
        .selection_range()
        .unwrap_or_else(|| TextRange::empty(editor.caret_offset()));
    Some(SourceChange {
        edit,
        selection: Some(FileRange { file_id, range }),
    })
}

/// Runs `action` on an editor of `range` in the sandbox and returns the change it made.
fn edit_in_sandbox(
    sandbox: &Sandbox,
    range: FileRange,
    name: &str,
    action: impl FnOnce(&RoverDb, &mut Editor) -> EditResult<()>,
) -> Option<SourceChange> {
    sandbox.run(|db| {
        let mut editor = editor_at(db, range)?;
        let original = editor.text().to_owned();
        match guarded(name, || action(db, &mut editor))? {
            Ok(()) => editor_change(&original, &editor),
            Err(error) => {
                tracing::debug!("`{name}` failed: {error}");
                None
            }
        }
    })
}

pub fn join_lines(
    sandbox: &Sandbox,
    file_id: rover_base::ids::FileId,
    ranges: &[TextRange],
) -> Option<SourceChange> {
    let mut ranges = ranges.to_vec();
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start()));
    let first = *ranges.last()?;
    edit_in_sandbox(
        sandbox,
        FileRange {
            file_id,
            range: first,
        },
        "JoinLines",
        |db, editor| {
            for range in &ranges {
                editor.remove_selection();
                editor.move_caret_to_offset(range.start());
                if !range.is_empty() {
                    editor.set_selection(range.start(), range.end());
                }
                join_lines::join_lines(db, editor)?;
            }
            Ok(())
        },
    )
}

pub fn move_statement(
    sandbox: &Sandbox,
    selection: FileRange,
    direction: MoveDirection,
) -> Option<SourceChange> {
    edit_in_sandbox(
        sandbox,
        selection,
        "MoveStatement",
        |db, editor| match direction {
            MoveDirection::Up => move_statement_up_down(db, editor, false),
            MoveDirection::Down => move_statement_up_down(db, editor, true),
            MoveDirection::Left => move_left_right(db, editor, false),
            MoveDirection::Right => move_left_right(db, editor, true),
        },
    )
}

/// Swaps the list element around the selection with its left or right neighbour.
fn move_left_right(db: &RoverDb, editor: &mut Editor, right: bool) -> EditResult<()> {
    commit_editor(db, editor)?;
    let file = rs_file_base(db, editor)?;
    let root = file.syntax(db);
    let (start, end) = selection(editor);
    let Some(token) = find_element_at(&root, start) else {
        return Ok(());
    };
    let selected = TextRange::new(start, end);
    for ancestor in token.parent_ancestors() {
        let elements = RsMoveLeftRightHandler.get_movable_sub_elements(db, &ancestor);
        if elements.len() < 2 {
            continue;
        }
        let Some(index) = elements
            .iter()
            .position(|element| element.text_range().contains_range(selected))
        else {
            continue;
        };
        let Some(other) = (if right {
            index.checked_add(1)
        } else {
            index.checked_sub(1)
        })
        .and_then(|other| elements.get(other)) else {
            return Ok(());
        };
        let moved = elements[index].text_range();
        let other = other.text_range();
        let (first, second) = if moved.start() < other.start() {
            (moved, other)
        } else {
            (other, moved)
        };
        let text = editor.text().to_owned();
        let slice = |range: TextRange| &text[std::ops::Range::<usize>::from(range)];
        let swapped = format!(
            "{}{}{}",
            slice(second),
            &text[usize::from(first.end())..usize::from(second.start())],
            slice(first)
        );
        let caret_relative = editor.caret_offset() - moved.start();
        editor
            .replace_string(TextRange::new(first.start(), second.end()), &swapped)
            .map_err(|error| failed(format!("cannot move: {error}")))?;
        let new_start = if right {
            second.end() - moved.len()
        } else {
            first.start()
        };
        editor.remove_selection();
        editor.move_caret_to_offset(new_start + caret_relative);
        if !selected.is_empty() {
            let offset = new_start;
            editor.set_selection(
                offset + (selected.start() - moved.start()),
                offset + (selected.end() - moved.start()),
            );
        }
        return commit_editor(db, editor);
    }
    Ok(())
}

/// The surround descriptors in the order of their registration.
fn surround_descriptors() -> [(&'static dyn SurroundDescriptor, SurrounderCategory); 2] {
    [
        (
            &RsExpressionSurroundDescriptor,
            SurrounderCategory::Expression,
        ),
        (
            &RsStatementsSurroundDescriptor,
            SurrounderCategory::Statement,
        ),
    ]
}

/// The surrounders applicable to the selection.
pub fn surrounders(db: &RoverDb, selection: FileRange) -> Vec<Surrounder> {
    let Some(file) = RsFile::from_file_id(db, selection.file_id) else {
        return Vec::new();
    };
    let mut seen = FxHashSet::default();
    let mut result = Vec::new();
    for (descriptor, category) in surround_descriptors() {
        let elements = descriptor.get_elements_to_surround(
            db,
            &file,
            selection.range.start(),
            selection.range.end(),
        );
        if elements.is_empty() {
            continue;
        }
        for surrounder in descriptor.get_surrounders() {
            if surrounder.is_applicable(db, &elements) && seen.insert(surrounder.class_name()) {
                result.push(Surrounder {
                    id: surrounder.class_name().to_owned(),
                    label: surrounder.get_template_description(),
                    category,
                });
            }
        }
    }
    result
}

pub fn surround_with(
    sandbox: &Sandbox,
    selection: FileRange,
    surrounder_id: &str,
) -> Option<SourceChange> {
    edit_in_sandbox(sandbox, selection, "SurroundWith", |db, editor| {
        let file =
            RsFile::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))?;
        let (start, end) = (selection.range.start(), selection.range.end());
        let target = surround_descriptors()
            .into_iter()
            .find_map(|(descriptor, _)| {
                let elements = descriptor.get_elements_to_surround(db, &file, start, end);
                if elements.is_empty() {
                    return None;
                }
                let surrounder = descriptor.get_surrounders().iter().find(|it| {
                    it.class_name() == surrounder_id && it.is_applicable(db, &elements)
                })?;
                Some((*surrounder, elements))
            });
        let Some((surrounder, elements)) = target else {
            return Err(failed(format!("`{surrounder_id}` has nothing to surround")));
        };
        let mut ctx = ActionContext::new(db).with_editor(editor);
        let range = surrounder.surround_elements(&mut ctx, &elements);
        ctx.commit()
            .map_err(|error| failed(format!("cannot surround: {error}")))?;
        if let Some(range) = range {
            editor.remove_selection();
            editor.move_caret_to_offset(range.start());
            editor.set_selection(range.start(), range.end());
        }
        Ok(())
    })
}

/// Completes the statement at `position`, adding missing semicolons and braces.
pub fn smart_enter(sandbox: &Sandbox, position: FilePosition) -> Option<SourceChange> {
    let range = FileRange {
        file_id: position.file_id,
        range: TextRange::empty(position.offset),
    };
    edit_in_sandbox(sandbox, range, "SmartEnter", |db, editor| {
        let file =
            RsFile::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))?;
        RsSmartEnterProcessor::new().process(db, editor, &file);
        editor.remove_selection();
        Ok(())
    })
}

/// Converts pasted JSON into structs, `RsConvertJsonToStructCopyPasteProcessor`.
pub fn paste_transform(
    sandbox: &Sandbox,
    range: FileRange,
    pasted_text: &str,
    mode: PasteMode,
) -> Option<(SourceChange, PasteKind)> {
    if mode == PasteMode::AutoImport {
        return None;
    }
    sandbox.run(|db| {
        let mut editor = editor_at(
            db,
            FileRange {
                file_id: range.file_id,
                range: TextRange::empty(range.range.start()),
            },
        )?;
        let original = editor.text().to_owned();
        editor.replace_string(range.range, pasted_text).ok()?;
        let pasted = TextRange::at(range.range.start(), TextSize::of(pasted_text));
        let expected = editor.text().to_owned();
        let bounds = editor.create_range_marker(pasted);
        editor.move_caret_to_offset(pasted.end());
        let preference = convert_json_to_struct_preference(db);
        set_convert_json_to_struct_preference(db, StoredPreference::Yes);
        let data = [PotentialJsonTransferableData::new(pasted_text.to_owned())];
        guarded("RsConvertJsonToStructCopyPasteProcessor", || {
            RsConvertJsonToStructCopyPasteProcessor.process_transferable_data(
                db,
                &mut editor,
                bounds,
                pasted.end(),
                &mut false,
                &data,
            )
        });
        set_convert_json_to_struct_preference(db, preference);
        if editor.text() == expected {
            return None;
        }
        Some((editor_change(&original, &editor)?, PasteKind::JsonToStruct))
    })
}

/// The types of the expressions around `position`, `RsExpressionTypeProvider`.
pub fn expression_types(
    db: &RoverDb,
    position: FilePosition,
    selection: Option<TextRange>,
) -> Vec<ExpressionTypeEntry> {
    let Some(root) = crate::engine::analysis::rust_root(db, position.file_id) else {
        return Vec::new();
    };
    let offset = selection.map_or(position.offset, |range| range.start());
    let Some(token) = find_element_at(&root, offset)
        .or_else(|| find_element_at(&root, offset.checked_sub(TextSize::new(1))?))
    else {
        return Vec::new();
    };
    let provider = RsExpressionTypeProvider;
    let render = |ty: &Ty| render_ty(db, ty);
    provider
        .get_expressions_at(db, &token)
        .into_iter()
        .filter(|element| selection.is_none_or(|selection| element.text_range() == selection))
        .map(|element| {
            let (ty, adjusted) = provider.get_type(db, &element);
            let ty_text = render(&ty);
            let deref_ty = adjusted
                .as_ref()
                .map(|adjusted| render(&adjusted.deref_ty))
                .filter(|it| *it != ty_text);
            let coerced_ty = adjusted
                .as_ref()
                .map(|adjusted| render(&adjusted.final_ty))
                .filter(|it| *it != ty_text);
            ExpressionTypeEntry {
                range: element.text_range(),
                ty: ty_text,
                coerced_ty,
                deref_ty,
            }
        })
        .collect()
}

/// A type as `RsExpressionTypeProvider` renders it.
fn render_ty(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &FxHashSet::default(),
        true,
        false,
        true,
        false,
    )
}

/// The occurrences of the local binding at `position`.
pub fn linked_editing_ranges(db: &RoverDb, position: FilePosition) -> Vec<TextRange> {
    let is_local = target_elements(db, position)
        .first()
        .is_some_and(|element| {
            element.psi().cast::<RsPatBinding>().is_some()
                && element.psi().file_id() == Some(position.file_id)
        });
    if !is_local {
        return Vec::new();
    }
    navigation::highlights(db, position)
        .into_iter()
        .filter(|usage| usage.file_id == position.file_id)
        .map(|usage| usage.range)
        .collect()
}

/// The code `ShareInPlaygroundAction` shares: the selection, or the whole file.
pub fn playground_code(db: &RoverDb, selection: FileRange) -> Option<PlaygroundCode> {
    let file = RsFile::from_file_id(db, selection.file_id)?;
    let text = db.file_text(selection.file_id)?;
    let has_selection = !selection.range.is_empty();
    let code = if has_selection {
        text.get(std::ops::Range::<usize>::from(selection.range))?
            .to_owned()
    } else {
        text.to_string()
    };
    Some(PlaygroundCode {
        text: code,
        has_selection,
        channel: ShareInPlaygroundAction::channel(db, &file),
        edition: ShareInPlaygroundAction::edition(db, &file).to_owned(),
    })
}

/// The client asked for confirmation before.
struct Confirmed;

impl ShareInPlaygroundUi for Confirmed {
    fn confirm_share(&mut self, _title: &str, _message: &str) -> bool {
        true
    }
}

/// Keeps the message of a failure.
#[derive(Default)]
struct Failures(parking_lot::Mutex<Option<String>>);

impl NotificationSink for Failures {
    fn notify(&self, notification: Notification) {
        if notification.severity == rover_base::notifications::NotificationSeverity::Error {
            *self.0.lock() = Some(notification.content);
        }
    }
}

/// Uploads the code to the playground, returning its URL.
pub fn share_in_playground(db: &RoverDb, selection: FileRange) -> Result<String, String> {
    let code = playground_code(db, selection).ok_or("Nothing to share here")?;
    let file = RsFile::from_file_id(db, selection.file_id).ok_or("Not a Rust file")?;
    let context = Context {
        file,
        text: code.text,
        has_selection: code.has_selection,
    };
    let failures = Failures::default();
    ShareInPlaygroundAction::perform_action(db, &context, &mut Confirmed, &failures).ok_or_else(
        || {
            failures
                .0
                .lock()
                .take()
                .unwrap_or_else(|| "Cannot share the code".to_owned())
        },
    )
}

/// The selection, or the caret, the elements to surround are looked up in.
fn selection(editor: &Editor) -> (TextSize, TextSize) {
    editor
        .selection_range()
        .map_or((editor.caret_offset(), editor.caret_offset()), |it| {
            (it.start(), it.end())
        })
}

/// The platform `LineMover`, registered after the language movers: moves the selected lines
/// over the adjacent line.
fn line_mover_available(editor: &Editor, info: &mut MoveInfo, down: bool) -> bool {
    let text = editor.text();
    let line_index = LineIndex::new(text);
    let line_of = |offset: TextSize| line_index.line_col(offset).map_or(0, |it| it.line);
    let (start, end) = selection(editor);
    let start_line = line_of(start);
    let mut end_line = line_of(end) + 1;
    if end > start && line_index.line_col(end).is_some_and(|it| it.col == 0) {
        end_line -= 1;
    }
    let max = line_index
        .line_col(TextSize::of(text))
        .map_or(0, |it| if it.col == 0 { it.line } else { it.line + 1 });
    if start_line == 0 && !down || end_line >= max && down {
        return false;
    }
    let near = if down { end_line } else { start_line - 1 };
    info.to_move = Some(LineRange::new(start_line, end_line));
    info.to_move2 = Some(LineRange::new(near, near + 1));
    true
}

/// The offset of the start of `line`, or the end of the text for the line after the last.
fn line_start_safe(text: &str, line: u32) -> usize {
    if line == 0 {
        return 0;
    }
    text.match_indices('\n')
        .nth(line as usize - 1)
        .map_or(text.len(), |(index, _)| index + 1)
}

fn line_contains_non_spaces(text: &str, line: u32) -> bool {
    text.split('\n')
        .nth(line as usize)
        .is_some_and(|it| !it.trim().is_empty())
}

/// Adjusts the indent of the non-blank lines of `range`.
fn indent_lines_in(db: &RoverDb, editor: &mut Editor, range: TextRange) -> EditResult<()> {
    let line_index = LineIndex::new(editor.text());
    let line_of = |offset: TextSize| line_index.line_col(offset).map_or(0, |it| it.line);
    let mut line1 = line_of(range.start());
    let mut line2 = line_of(range.end());
    while !line_contains_non_spaces(editor.text(), line1) && line1 < line2 {
        line1 += 1;
    }
    while !line_contains_non_spaces(editor.text(), line2) && line1 < line2 {
        line2 -= 1;
    }
    for line in line1..=line2 {
        let offset = line_start_safe(editor.text(), line);
        if offset >= editor.text().len() {
            break;
        }
        adjust_line_indent(db, editor, TextSize::new(offset as u32))
            .map_err(|error| failed(format!("cannot adjust the indent: {error}")))?;
    }
    Ok(())
}

/// Moves the statement at the caret up or down: the first mover available at the caret swaps
/// the source lines with the target lines, then reindents them.
fn move_statement_up_down(db: &RoverDb, editor: &mut Editor, down: bool) -> EditResult<()> {
    commit_editor(db, editor)?;
    let file = rs_file_base(db, editor)?;
    let mut info = MoveInfo::default();
    let mover = ALL_STATEMENT_UP_DOWN_MOVERS
        .iter()
        .find(|mover| mover.check_available(db, editor, &file, &mut info, down));
    if mover.is_none() && !line_mover_available(editor, &mut info, down) {
        return Ok(());
    }
    if info.to_move2.is_none() {
        return Ok(());
    }
    if let Some(mover) = mover {
        mover.before_move(db, editor, &mut info, down);
    }
    let (Some(to_move), Some(to_move2)) = (info.to_move.clone(), info.to_move2.clone()) else {
        return Ok(());
    };
    let text = editor.text().to_owned();
    let start = line_start_safe(&text, to_move.start_line);
    let end = line_start_safe(&text, to_move.end_line);
    let start2 = line_start_safe(&text, to_move2.start_line);
    let end2 = line_start_safe(&text, to_move2.end_line);
    let mut range1 = TextRange::new(TextSize::new(start as u32), TextSize::new(end as u32));
    let mut range2 = TextRange::new(TextSize::new(start2 as u32), TextSize::new(end2 as u32));
    if (to_move.start_line, to_move.end_line) != (to_move2.start_line, to_move2.end_line)
        && range1 != range2
    {
        if start < end2 && start2 < end {
            return Err(failed(format!(
                "Cannot perform move: wrong move ranges {start}:{end} vs {start2}:{end2}"
            )));
        }
        let caret_relative = usize::from(editor.caret_offset()) as i64 - start as i64;
        let selection = editor.selection_range();
        let (first, second) = if start < start2 {
            ((start, end), (start2, end2))
        } else {
            ((start2, end2), (start, end))
        };
        let swapped = format!(
            "{}{}{}",
            &text[second.0..second.1],
            &text[first.1..second.0],
            &text[first.0..first.1]
        );
        editor
            .replace_string(
                TextRange::new(
                    TextSize::new(first.0 as u32),
                    TextSize::new(second.1 as u32),
                ),
                &swapped,
            )
            .map_err(|error| failed(format!("cannot move: {error}")))?;
        let (new1, new2) = if start < start2 {
            ((start, start + end2 - start2), (start + end2 - end, end2))
        } else {
            ((start2 + end - end2, end), (start2, start2 + end - start))
        };
        let mut ranges = [new1, new2];
        for index in 0..2 {
            let (range_start, range_end) = ranges[index];
            let text = editor.text();
            if range_start == range_end || text.as_bytes()[range_end - 1] != b'\n' {
                editor
                    .insert_string(TextSize::new(range_end as u32), "\n")
                    .map_err(|error| failed(format!("cannot move: {error}")))?;
                ranges[index].1 += 1;
                let other = 1 - index;
                if ranges[other].0 >= range_end {
                    ranges[other].0 += 1;
                    ranges[other].1 += 1;
                }
            }
        }
        range1 = TextRange::new(
            TextSize::new(ranges[0].0 as u32),
            TextSize::new(ranges[0].1 as u32),
        );
        range2 = TextRange::new(
            TextSize::new(ranges[1].0 as u32),
            TextSize::new(ranges[1].1 as u32),
        );
        if let Some(selection) = selection {
            let relative_start = usize::from(selection.start()).saturating_sub(start);
            let relative_end =
                (end - start).min(usize::from(selection.end()).saturating_sub(start));
            let base = usize::from(range2.start());
            editor.set_selection(
                TextSize::new((base + relative_start) as u32),
                TextSize::new((base + relative_end) as u32),
            );
        }
        let caret = (i64::from(u32::from(range2.start())) + caret_relative).max(0);
        editor.move_caret_to_offset(TextSize::new(caret as u32));
    }
    commit_editor(db, editor)?;
    info.range1 = Some(editor.create_range_marker(range1));
    info.range2 = Some(editor.create_range_marker(range2));
    if let Some(mover) = mover {
        let file = rs_file_base(db, editor)?;
        mover.after_move(db, editor, &file, &mut info, down);
        commit_editor(db, editor)?;
    }
    let marker_range = |editor: &Editor, id| editor.marker_range(id);
    if info.indent_target
        && let Some(range) = info.range2.and_then(|id| marker_range(editor, id))
    {
        indent_lines_in(db, editor, range)?;
    }
    if info.indent_source
        && let Some(range) = info.range1.and_then(|id| marker_range(editor, id))
    {
        indent_lines_in(db, editor, range)?;
    }
    commit_editor(db, editor)
}
