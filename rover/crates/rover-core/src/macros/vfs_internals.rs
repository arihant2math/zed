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

    /// Whether the content of `file` was rewritten and the stored copy must be reloaded.
    pub fn is_marked_for_content_reload(db: &RoverDb, file: FileId) -> bool {
        db.macro_overlay().is_marked_for_content_reload(file)
    }

    pub fn reload_file_if_needed(db: &RoverDb, file: FileId) -> Result<(), VfsError> {
        if VfsInternals::is_marked_for_content_reload(db, file) {
            db.vfs().read_text(file)?;
            db.macro_overlay().content_reloaded(file);
        }
        Ok(())
    }

    /// The hash of the stored content of `file`; `None` if content hashing is disabled or the
    /// file is invalid.
    pub fn get_content_hash_if_stored(db: &RoverDb, file: FileId) -> Option<HashCode> {
        let text = db.vfs().read_text(file).ok()?;
        Some(VfsInternals::calculate_content_hash(text.as_bytes()))
    }

    /// The content hash of a file with `file_content`: the hash of the content length, a zero
    /// byte and the content.
    pub fn calculate_content_hash(file_content: &[u8]) -> HashCode {
        HashCode::compute_with(|hasher| {
            hasher.update(file_content.len().to_string().as_bytes());
            hasher.update(b"\0");
            hasher.update(file_content);
        })
    }
}

#[derive(Debug)]
pub enum ContentHashResult {
    Disabled,
    Ok(HashCode),
    Err(VfsError),
}
