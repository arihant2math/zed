//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/VfsInternals.kt

use rover_base::ids::FileId;
use rover_base::stdext::HashCode;
use rover_base::vfs::VfsError;
use rover_db::RoverDb;

/// Access to the content bookkeeping of the VFS.
#[derive(Debug, Clone, Copy, Default)]
pub struct VfsInternals;

impl VfsInternals {
    /// The flag of files whose content must be reloaded from their file system.
    pub const MUST_RELOAD_CONTENT: i32 = 0x08;

    pub fn is_marked_for_content_reload(db: &RoverDb, file: FileId) -> bool {
        todo!()
    }

    pub fn reload_file_if_needed(db: &RoverDb, file: FileId) -> Result<(), VfsError> {
        todo!()
    }

    /// The hash of the stored content of `file`; `None` if content hashing is disabled or the
    /// file is invalid.
    pub fn get_content_hash_if_stored(db: &RoverDb, file: FileId) -> Option<HashCode> {
        todo!()
    }

    /// The content hash of a file with `file_content`: the hash of the content length, a zero
    /// byte and the content.
    pub fn calculate_content_hash(file_content: &[u8]) -> HashCode {
        todo!()
    }
}

#[derive(Debug)]
pub enum ContentHashResult {
    Disabled,
    Ok(HashCode),
    Err(VfsError),
}
