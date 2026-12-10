//! The undo history of the test editor: the part of the platform `UndoManager` the tests drive
//! through `$Undo` and `$Redo`.
//!
//! Every command that changes the document of the editor becomes an undoable group remembering
//! the editor state before and after it. Consecutive commands of the same group (typing in one
//! document) merge into one group, which a single undo reverts.

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_ide::framework::Editor;

/// The group id of a command; consecutive commands with the same id are undone together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandGroupId {
    /// Typing in the document of the file, the group of `TypedAction` commands.
    Typing(FileId),
}

/// The text, caret and selection of an editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorState {
    pub file: FileId,
    pub text: String,
    pub caret: TextSize,
    pub selection: Option<TextRange>,
}

impl EditorState {
    pub fn of(editor: &Editor) -> EditorState {
        EditorState {
            file: editor.file_id(),
            text: editor.text().to_owned(),
            caret: editor.caret_offset(),
            selection: editor.selection_range(),
        }
    }
}

#[derive(Debug)]
struct UndoableGroup {
    group_id: Option<CommandGroupId>,
    before: EditorState,
    after: EditorState,
}

#[derive(Debug, Default)]
pub struct UndoManager {
    undo_stack: Vec<UndoableGroup>,
    redo_stack: Vec<UndoableGroup>,
}

impl UndoManager {
    /// Records a finished command that turned the editor state `before` into `after`. Commands
    /// that don't change the document or switch to another file aren't undoable.
    pub fn command_finished(
        &mut self,
        group_id: Option<CommandGroupId>,
        before: EditorState,
        after: EditorState,
    ) {
        if before.file != after.file || before.text == after.text {
            return;
        }
        self.redo_stack.clear();
        if let Some(last) = self.undo_stack.last_mut()
            && group_id.is_some()
            && last.group_id == group_id
            && last.after.file == before.file
            && last.after.text == before.text
        {
            last.after = after;
            return;
        }
        self.undo_stack.push(UndoableGroup {
            group_id,
            before,
            after,
        });
    }

    /// Takes the last group changing the document of `file` and returns the state to restore.
    pub fn undo(&mut self, file: FileId) -> Option<EditorState> {
        let group = take_last_of(&mut self.undo_stack, file)?;
        let state = group.before.clone();
        self.redo_stack.push(group);
        Some(state)
    }

    /// Takes the last undone group of `file` and returns the state to restore.
    pub fn redo(&mut self, file: FileId) -> Option<EditorState> {
        let group = take_last_of(&mut self.redo_stack, file)?;
        let state = group.after.clone();
        self.undo_stack.push(group);
        Some(state)
    }
}

fn take_last_of(stack: &mut Vec<UndoableGroup>, file: FileId) -> Option<UndoableGroup> {
    let index = stack.iter().rposition(|group| group.before.file == file)?;
    Some(stack.remove(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(text: &str, caret: u32) -> EditorState {
        EditorState {
            file: FileId(0),
            text: text.to_owned(),
            caret: TextSize::new(caret),
            selection: None,
        }
    }

    #[test]
    fn typing_merges_into_one_group() {
        let mut manager = UndoManager::default();
        let typing = Some(CommandGroupId::Typing(FileId(0)));
        manager.command_finished(typing, state("", 0), state("a", 1));
        manager.command_finished(typing, state("a", 1), state("ab", 2));
        manager.command_finished(None, state("ab", 2), state("abc", 3));
        assert_eq!(manager.undo(FileId(0)), Some(state("ab", 2)));
        assert_eq!(manager.undo(FileId(0)), Some(state("", 0)));
        assert_eq!(manager.undo(FileId(0)), None);
        assert_eq!(manager.redo(FileId(0)), Some(state("ab", 2)));
    }

    #[test]
    fn unchanged_document_is_not_undoable() {
        let mut manager = UndoManager::default();
        manager.command_finished(None, state("a", 0), state("a", 1));
        assert_eq!(manager.undo(FileId(0)), None);
    }
}
