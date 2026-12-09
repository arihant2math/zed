//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsGlobalIndexFilterForMacroExpansionFileSystem.kt

use rover_base::ids::FileId;
use rover_db::RoverDb;

use crate::macros::macro_expansion_manager::MacroExpansionManager;

/// The indices macro expansion files are excluded from. Bump `MACRO_STORAGE_VERSION` when
/// changing the set.
const DISABLED_INDICES: [&str; 3] = [
    // The word index is disabled only for performance reasons. Note that it is used by
    // reference search, so stuff like find usages does not work in macro expansions. Enable it
    // if reference search in macro expansions is needed.
    "IdIndex",
    // The trigram index is disabled for performance reasons and in order to exclude macro
    // expansions from full-text search results.
    "Trigram.Index",
    // The file name index is disabled in order to exclude macro expansions from file name
    // search results.
    "FilenameIndex",
];

/// Excludes macro expansion files from text search indices.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsGlobalIndexFilterForMacroExpansionFileSystem;

impl RsGlobalIndexFilterForMacroExpansionFileSystem {
    pub fn is_excluded_from_index(&self, db: &RoverDb, file: FileId, index_name: &str) -> bool {
        DISABLED_INDICES.contains(&index_name) && MacroExpansionManager::is_expansion_file(db, file)
    }

    /// Only files of the macro expansion file system are excluded, and they are dropped by
    /// bumping `MACRO_STORAGE_VERSION`, so the filter does not force reindexing of anything.
    pub fn affects_index(&self, _index_name: &str) -> bool {
        false
    }

    pub fn get_version(&self) -> i32 {
        0
    }
}
