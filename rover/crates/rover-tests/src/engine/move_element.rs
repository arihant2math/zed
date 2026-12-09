//! The `MoveElementLeft` and `MoveElementRight` actions, IntelliJ's
//! `MoveElementLeftRightActionHandler` driving `RsMoveLeftRightHandler`.

use std::ops::Range;

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_ide::actions::RsMoveLeftRightHandler;
use rover_ide::framework::{Editor, find_element_at};
use rover_syntax::red::SyntaxNode;
use rover_test_harness::hooks::{HookError, HookResult};

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

/// Moves the elements under the selection (or the element at the caret) of a list past their
/// left or right neighbour; does nothing if there is no such list or neighbour.
pub fn move_element_left_right(db: &RoverDb, editor: &mut Editor, left: bool) -> HookResult<()> {
    editor
        .commit(db)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))?;
    let Some(file) = RsFileBase::from_file_id(db, editor.file_id()) else {
        return Ok(());
    };
    let root = file.syntax(db);
    let (selection_start, selection_end) = editor
        .selection_range()
        .map_or((editor.caret_offset(), editor.caret_offset()), |it| {
            (it.start(), it.end())
        });
    let Some(elements) = element_list_in_file(db, &root, selection_start, selection_end) else {
        return Ok(());
    };
    let Some(range) = range_of_elements_to_move(&elements, selection_start, selection_end, left)
    else {
        return Ok(());
    };

    let to_move = TextRange::new(
        elements[range.start].text_range().start(),
        elements[range.end - 1].text_range().end(),
    );
    let other = elements[if left { range.start - 1 } else { range.end }].text_range();
    let trim = |offset: TextSize| offset.clamp(to_move.start(), to_move.end());
    let selection_start = trim(selection_start);
    let selection_end = trim(selection_end);
    let caret_offset = trim(editor.caret_offset());

    let (first, second) = if to_move.start() < other.start() {
        (to_move, other)
    } else {
        (other, to_move)
    };
    let text = editor.text();
    let swapped = [
        &text[second],
        &text[TextRange::new(first.end(), second.start())],
        &text[first],
    ]
    .concat();
    editor
        .replace_string(first.cover(second), &swapped)
        .map_err(|error| failed(format!("cannot move the element: {error:?}")))?;

    let shift = |offset: TextSize| {
        if to_move.start() < other.start() {
            offset + (other.end() - to_move.end())
        } else {
            offset - (to_move.start() - other.start())
        }
    };
    editor.move_caret_to_offset(shift(caret_offset));
    if selection_start < selection_end {
        editor.set_selection(shift(selection_start), shift(selection_end));
    } else {
        editor.remove_selection();
    }
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

/// The movable list containing the range from `start` to `end`, falling back to the leaf
/// before an empty range.
fn element_list_in_file(
    db: &RoverDb,
    root: &SyntaxNode,
    start: TextSize,
    end: TextSize,
) -> Option<Vec<SyntaxNode>> {
    let start_element = find_element_at(root, start)?;
    if end > start {
        let end_element = find_element_at(root, end - TextSize::from(1))?;
        let common = start_element
            .parent_ancestors()
            .find(|it| it.text_range().contains_range(end_element.text_range()))?;
        return element_list(db, common, start, end);
    }
    let list = element_list(db, start_element.parent()?, start, start);
    if list.is_some() || start == TextSize::ZERO {
        return list;
    }
    let start_element = find_element_at(root, start - TextSize::from(1))?;
    element_list(db, start_element.parent()?, start, start)
}

/// The movable sub-elements of `element` or its closest ancestor having at least two of them,
/// sorted by offset, such that the range from `start` to `end` lies within them without
/// covering all of them.
fn element_list(
    db: &RoverDb,
    element: SyntaxNode,
    start: TextSize,
    end: TextSize,
) -> Option<Vec<SyntaxNode>> {
    element.ancestors().find_map(|element| {
        let mut elements = RsMoveLeftRightHandler.get_movable_sub_elements(db, &element);
        if elements.len() < 2 {
            return None;
        }
        elements.sort_by_key(|it| it.text_range().start());
        let first = elements[0].text_range();
        let last = elements[elements.len() - 1].text_range();
        (start >= first.start()
            && end <= last.end()
            && (start >= first.end() || end <= last.start()))
        .then_some(elements)
    })
}

/// The indices of the elements to move, or `None` if they are at the edge of the list in the
/// direction of the move.
fn range_of_elements_to_move(
    elements: &[SyntaxNode],
    start: TextSize,
    end: TextSize,
    left: bool,
) -> Option<Range<usize>> {
    let range = if start == end {
        let index = elements
            .iter()
            .position(|it| it.text_range().contains_inclusive(start))?;
        index..index + 1
    } else {
        let first = elements
            .iter()
            .position(|it| start < it.text_range().end())?;
        let end = elements
            .iter()
            .take_while(|it| end > it.text_range().start())
            .count();
        first..end
    };
    let at_edge = if left {
        range.start == 0
    } else {
        range.end == elements.len()
    };
    (!range.is_empty() && !at_edge).then_some(range)
}
