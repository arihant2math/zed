use std::fmt;

use dashmap::DashMap;
use rover_base::ids::FileId;
use rover_base::vfs::{Vfs, VfsPath};
use rustc_hash::FxBuildHasher;

/// The macro expansion layer of the VFS: expanded Rust files stored under virtual
/// `macro://` paths. Files are only created, changed and deleted by write transactions
/// ([`crate::db::Change::write_macro_expansion`]), which also index them, so that items
/// produced by macros are found by stub index queries in [`crate::index::GlobalSearchScope::WithMacros`].
#[derive(Default)]
pub struct MacroExpansionOverlay {
    files: DashMap<FileId, VfsPath, FxBuildHasher>,
}

impl MacroExpansionOverlay {
    pub fn new() -> MacroExpansionOverlay {
        MacroExpansionOverlay::default()
    }

    /// The VFS path of the expansion file at `path`, relative to the expansion root.
    pub fn vfs_path(path: &str) -> VfsPath {
        VfsPath::new_macro(path)
    }

    pub fn is_expansion_path(path: &VfsPath) -> bool {
        path.is_macro()
    }

    pub fn contains(&self, file_id: FileId) -> bool {
        self.files.contains_key(&file_id)
    }

    /// The id of the existing expansion file at `path`.
    pub fn file_id(&self, vfs: &Vfs, path: &str) -> Option<FileId> {
        let file_id = vfs.file_id(&MacroExpansionOverlay::vfs_path(path))?;
        self.contains(file_id).then_some(file_id)
    }

    pub fn path(&self, file_id: FileId) -> Option<VfsPath> {
        self.files.get(&file_id).map(|path| path.clone())
    }

    /// All expansion files, ordered by id.
    pub fn files(&self) -> Vec<FileId> {
        let mut files: Vec<FileId> = self.files.iter().map(|it| *it.key()).collect();
        files.sort_unstable();
        files
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub(crate) fn file_written(&self, file_id: FileId, path: &VfsPath) {
        if MacroExpansionOverlay::is_expansion_path(path) {
            self.files.insert(file_id, path.clone());
        }
    }

    pub(crate) fn file_deleted(&self, file_id: FileId) {
        self.files.remove(&file_id);
    }
}

impl fmt::Debug for MacroExpansionOverlay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacroExpansionOverlay")
            .field("files", &self.files.len())
            .finish()
    }
}
