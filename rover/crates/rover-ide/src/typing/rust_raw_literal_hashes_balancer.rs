//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RustRawLiteralHashesBalancer.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;

use crate::framework::editor::Editor;
use crate::typing::rs_enableable_backspace_handler_delegate::RsEnableableBackspaceHandlerDelegate;
use crate::typing::utils::{HighlighterIterator, TypedHandlerResult};

/// Inserts a `#` on the other side of a raw literal when a `#` is typed next to its hashes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsRawLiteralHashesInserter;

impl RsRawLiteralHashesInserter {
    /// Called before `c` is inserted at the caret of `editor`, whose file is committed to `db`.
    pub fn before_char_typed(
        &self,
        db: &RoverDb,
        c: char,
        editor: &mut Editor,
    ) -> TypedHandlerResult {
        todo!()
    }
}

/// Deletes a `#` on the other side of a raw literal when a `#` next to its hashes is deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct RsRawLiteralHashesDeleter {
    enabled: bool,
    /// The opening and closing hashes of the literal before the deletion.
    offsets: Option<(TextRange, TextRange)>,
}

impl RsRawLiteralHashesDeleter {
    pub fn new() -> RsRawLiteralHashesDeleter {
        RsRawLiteralHashesDeleter::default()
    }
}

impl RsEnableableBackspaceHandlerDelegate for RsRawLiteralHashesDeleter {
    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn deleting(&mut self, db: &RoverDb, c: char, editor: &mut Editor) -> bool {
        todo!()
    }

    fn deleted(&mut self, db: &RoverDb, c: char, editor: &mut Editor) -> bool {
        todo!()
    }
}

/// The ranges of the opening and closing hashes of the valid raw literal at `iterator`, in
/// document offsets.
fn get_hashes_offsets(iterator: &HighlighterIterator<'_>) -> Option<(TextRange, TextRange)> {
    todo!()
}
