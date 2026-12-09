//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsEnableableBackspaceHandlerDelegate.kt

use rover_db::RoverDb;

use crate::framework::editor::Editor;

/// A backspace handler that decides before a char is deleted whether it handles the deletion,
/// IntelliJ's `BackspaceHandlerDelegate` with the decision carried over to
/// [`char_deleted`](Self::char_deleted).
pub trait RsEnableableBackspaceHandlerDelegate {
    fn is_enabled(&self) -> bool;

    fn set_enabled(&mut self, enabled: bool);

    /// Called before `c` is deleted from the document of `editor`.
    fn before_char_deleted(&mut self, db: &RoverDb, c: char, editor: &mut Editor) {
        let enabled = self.deleting(db, c, editor);
        self.set_enabled(enabled);
    }

    /// Called after `c` was deleted from the document of `editor`. Returns whether the
    /// remaining handlers should be skipped.
    fn char_deleted(&mut self, db: &RoverDb, c: char, editor: &mut Editor) -> bool {
        if !self.is_enabled() {
            return false;
        }
        self.deleted(db, c, editor)
    }

    /// Determines whether this handler applies to the context and performs the necessary
    /// actions before `c` is deleted.
    fn deleting(&mut self, _db: &RoverDb, _c: char, _editor: &mut Editor) -> bool {
        true
    }

    /// Performs the action after `c` was deleted. Returns whether this handler succeeded and the
    /// remaining handlers should be skipped.
    fn deleted(&mut self, _db: &RoverDb, _c: char, _editor: &mut Editor) -> bool {
        false
    }
}
