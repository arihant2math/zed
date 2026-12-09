//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsFileTypeOverriderForMacroExpansionFileSystem.kt

use rover_base::ids::FileId;
use rover_db::RoverDb;
use rover_db::files::FileKind;

use crate::macros::macro_expansion_manager::MacroExpansionManager;

/// Makes every file of the macro expansion file system a Rust file.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFileTypeOverriderForMacroExpansionFileSystem;

impl RsFileTypeOverriderForMacroExpansionFileSystem {
    pub fn get_overridden_file_type(&self, db: &RoverDb, file: FileId) -> Option<FileKind> {
        let is_expansion_file =
            !db.vfs().is_directory(file) && MacroExpansionManager::is_expansion_file(db, file);
        is_expansion_file.then_some(FileKind::Rust)
    }
}
