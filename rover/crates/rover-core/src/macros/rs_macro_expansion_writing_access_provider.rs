//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroExpansionWritingAccessProvider.kt

use rover_base::ids::FileId;
use rover_db::RoverDb;

use crate::macros::macro_expansion_manager::MacroExpansionManager;

/// Forbids editing macro expansion files.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMacroExpansionWritingAccessProvider;

impl RsMacroExpansionWritingAccessProvider {
    /// The files of `files` that can't be written.
    pub fn request_writing(&self, db: &RoverDb, files: &[FileId]) -> Vec<FileId> {
        files
            .iter()
            .copied()
            .filter(|&file| MacroExpansionManager::is_expansion_file(db, file))
            .collect()
    }

    pub fn is_potentially_writable(&self, db: &RoverDb, file: FileId) -> bool {
        !MacroExpansionManager::is_expansion_file(db, file)
    }
}
