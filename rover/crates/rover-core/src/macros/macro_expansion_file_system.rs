//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionFileSystem.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionVfsBatch.kt

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use indexmap::IndexMap;
use parking_lot::RwLock;
use rover_base::ids::CratePersistentId;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::stdext::HashCode;
use rover_db::{AppliedChange, Change, ChangeError, RoverDb};
use smol_str::SmolStr;

use crate::macros::range_map::RangeMap;

/// The root directory of all macro expansion files.
pub const MACRO_EXPANSION_VFS_ROOT: &str = "rust_expanded_macros";

/// `"<mix_hash>_<order>_<version>.rs"` → `"<m>/<i>/<mix_hash>_<order>_<version>.rs"`
pub fn expansion_name_to_path(name: &str) -> String {
    let mut chars = name.chars();
    let first = chars.next().unwrap_or('_');
    let second = chars.next().unwrap_or('_');
    format!("{first}/{second}/{name}")
}

/// The directory of the expansion files of a project: `"/rust_expanded_macros/<project_dir>"`.
pub fn macro_expansion_content_root(project_directory_name: &str) -> String {
    format!("/{MACRO_EXPANSION_VFS_ROOT}/{project_directory_name}")
}

/// The file tree of macro expansion files.
///
/// Expansions are stored at `"/rust_expanded_macros/<project_dir>/<crate_id>/a/b/<mix_hash>_<order>_<version>.rs"`
/// (see [`expansion_name_to_path`]). The tree keeps per-file metadata (length, content hash and
/// the [`RangeMap`] attribute mapping the expansion to its macro call body) while the contents
/// live in the `macro://` layer of the VFS ([`rover_db::macro_overlay::MacroExpansionOverlay`]).
///
/// The tree and the overlay are only changed together, by applying a [`MacroExpansionVfsBatch`]
/// in a write phase, so the tree always describes the expansion files known to the database.
#[derive(Debug)]
pub struct MacroExpansionFileSystem {
    root: RwLock<FsDir>,
    modification_tracker: AtomicModificationCounter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsItem {
    Dir(FsDir),
    File(FsFile),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsDir {
    pub name: SmolStr,
    pub timestamp: u64,
    children: IndexMap<SmolStr, FsItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsFile {
    pub name: SmolStr,
    pub timestamp: u64,
    pub length: u32,
    pub content_hash: HashCode,
    pub range_map: Option<Arc<RangeMap>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FsException {
    #[error("{0} (No such file or directory)")]
    ItemNotFound(String),
    #[error("{0} (Not a directory)")]
    ItemIsNotADirectory(String),
    #[error("{0} (Is a directory)")]
    ItemIsADirectory(String),
    #[error("{0} (File exists)")]
    ItemAlreadyExists(String),
    #[error("{0} (Illegal path)")]
    IllegalPath(String),
}

fn current_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |it| it.as_millis() as u64)
}

fn bumped(timestamp: u64) -> u64 {
    current_timestamp().max(timestamp + 1)
}

impl FsItem {
    pub fn name(&self) -> &SmolStr {
        match self {
            FsItem::Dir(it) => &it.name,
            FsItem::File(it) => &it.name,
        }
    }

    pub fn timestamp(&self) -> u64 {
        match self {
            FsItem::Dir(it) => it.timestamp,
            FsItem::File(it) => it.timestamp,
        }
    }

    pub fn as_dir(&self) -> Option<&FsDir> {
        match self {
            FsItem::Dir(it) => Some(it),
            FsItem::File(_) => None,
        }
    }

    pub fn as_file(&self) -> Option<&FsFile> {
        match self {
            FsItem::File(it) => Some(it),
            FsItem::Dir(_) => None,
        }
    }
}

impl FsDir {
    pub fn new(name: impl Into<SmolStr>) -> FsDir {
        FsDir {
            name: name.into(),
            timestamp: current_timestamp(),
            children: IndexMap::new(),
        }
    }

    pub fn children(&self) -> impl Iterator<Item = &FsItem> {
        self.children.values()
    }

    pub fn find_child(&self, name: &str) -> Option<&FsItem> {
        self.children.get(name)
    }

    pub fn list(&self) -> Vec<SmolStr> {
        self.children.keys().cloned().collect()
    }

    fn bump_timestamp(&mut self) {
        self.timestamp = bumped(self.timestamp);
    }

    fn add_child(&mut self, item: FsItem, bump: bool, override_: bool) -> Result<(), FsException> {
        let name = item.name().clone();
        if name.is_empty() {
            return Err(FsException::IllegalPath(name.to_string()));
        }
        if override_ {
            self.children.shift_remove(&name);
        } else if self.children.contains_key(&name) {
            return Err(FsException::ItemAlreadyExists(format!(
                "File `{name}` already exists"
            )));
        }
        self.children.insert(name, item);
        if bump {
            self.bump_timestamp();
        }
        Ok(())
    }

    fn remove_child(&mut self, name: &str, bump: bool) -> Option<FsItem> {
        let removed = self.children.shift_remove(name);
        if bump {
            self.bump_timestamp();
        }
        removed
    }

    fn clear(&mut self, bump: bool) {
        self.children.clear();
        if bump {
            self.bump_timestamp();
        }
    }
}

fn segments(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|it| !it.is_empty())
}

fn split_filename_and_parent(path: &str) -> Result<(&str, &str), FsException> {
    let index = path
        .rfind('/')
        .ok_or_else(|| FsException::IllegalPath(path.to_owned()))?;
    Ok((&path[..index], &path[index + 1..]))
}

impl FsDir {
    fn find(&self, path: &str) -> Option<&FsItem> {
        let mut segments = segments(path);
        let first = segments.next()?;
        let mut item = self.children.get(first)?;
        for segment in segments {
            item = item.as_dir()?.children.get(segment)?;
        }
        Some(item)
    }

    /// The directory at `path`, creating missing directories if `mkdirs` is set.
    fn find_dir_mut(&mut self, path: &str, mkdirs: bool) -> Result<&mut FsDir, FsException> {
        let mut dir = self;
        for segment in segments(path) {
            if !dir.children.contains_key(segment) {
                if !mkdirs {
                    return Err(FsException::ItemNotFound(path.to_owned()));
                }
                dir.add_child(FsItem::Dir(FsDir::new(segment)), false, false)?;
            }
            dir = match dir.children.get_mut(segment) {
                Some(FsItem::Dir(child)) => child,
                _ => return Err(FsException::ItemIsNotADirectory(path.to_owned())),
            };
        }
        Ok(dir)
    }

    fn find_file_mut(&mut self, path: &str) -> Result<&mut FsFile, FsException> {
        let (parent, name) = split_filename_and_parent(path)?;
        match self.find_dir_mut(parent, false)?.children.get_mut(name) {
            Some(FsItem::File(file)) => Ok(file),
            Some(FsItem::Dir(_)) => Err(FsException::ItemIsADirectory(path.to_owned())),
            None => Err(FsException::ItemNotFound(path.to_owned())),
        }
    }
}

impl Default for MacroExpansionFileSystem {
    fn default() -> MacroExpansionFileSystem {
        MacroExpansionFileSystem::new()
    }
}

impl MacroExpansionFileSystem {
    pub const PROTOCOL: &str = "rust-macros";

    pub fn new() -> MacroExpansionFileSystem {
        MacroExpansionFileSystem {
            root: RwLock::new(FsDir::new("/")),
            modification_tracker: AtomicModificationCounter::new(),
        }
    }

    pub fn get_instance(db: &RoverDb) -> Arc<MacroExpansionFileSystem> {
        db.service_or_register(|| Arc::new(MacroExpansionFileSystem::new()))
    }

    /// Incremented every time a batch of expansion files is applied.
    pub fn modification_tracker(&self) -> &AtomicModificationCounter {
        &self.modification_tracker
    }

    pub fn exists(&self, path: &str) -> bool {
        segments(path).next().is_none() || self.root.read().find(path).is_some()
    }

    pub fn is_directory(&self, path: &str) -> bool {
        segments(path).next().is_none()
            || self
                .root
                .read()
                .find(path)
                .is_some_and(|it| it.as_dir().is_some())
    }

    pub fn list(&self, path: &str) -> Vec<SmolStr> {
        let root = self.root.read();
        if segments(path).next().is_none() {
            return root.list();
        }
        root.find(path)
            .and_then(FsItem::as_dir)
            .map(FsDir::list)
            .unwrap_or_default()
    }

    pub fn timestamp(&self, path: &str) -> Option<u64> {
        let root = self.root.read();
        if segments(path).next().is_none() {
            return Some(root.timestamp);
        }
        root.find(path).map(FsItem::timestamp)
    }

    pub fn file(&self, path: &str) -> Option<FsFile> {
        self.root
            .read()
            .find(path)
            .and_then(FsItem::as_file)
            .cloned()
    }

    pub fn length(&self, path: &str) -> Option<u32> {
        self.root
            .read()
            .find(path)
            .and_then(FsItem::as_file)
            .map(|it| it.length)
    }

    pub fn content_hash(&self, path: &str) -> Option<HashCode> {
        self.root
            .read()
            .find(path)
            .and_then(FsItem::as_file)
            .map(|it| it.content_hash)
    }

    /// The [`RangeMap`] attribute of the expansion file at `path`.
    pub fn range_map(&self, path: &str) -> Option<Arc<RangeMap>> {
        self.root
            .read()
            .find(path)
            .and_then(FsItem::as_file)
            .and_then(|it| it.range_map.clone())
    }

    /// A snapshot of the directory at `path`.
    pub fn get_directory(&self, path: &str) -> Option<FsDir> {
        let root = self.root.read();
        if segments(path).next().is_none() {
            return Some(root.clone());
        }
        root.find(path).and_then(FsItem::as_dir).cloned()
    }

    pub fn create_file(
        &self,
        path: &str,
        length: u32,
        content_hash: HashCode,
        range_map: Option<Arc<RangeMap>>,
        mkdirs: bool,
    ) -> Result<(), FsException> {
        let (parent_name, name) = split_filename_and_parent(path)?;
        let mut root = self.root.write();
        let parent = root.find_dir_mut(parent_name, mkdirs)?;
        let file = FsFile {
            name: name.into(),
            timestamp: current_timestamp(),
            length,
            content_hash,
            range_map,
        };
        parent.add_child(FsItem::File(file), false, false)
    }

    pub fn set_file_content(
        &self,
        path: &str,
        length: u32,
        content_hash: HashCode,
    ) -> Result<(), FsException> {
        let mut root = self.root.write();
        let file = root.find_file_mut(path)?;
        file.length = length;
        file.content_hash = content_hash;
        file.timestamp = bumped(file.timestamp);
        Ok(())
    }

    pub fn write_range_map(
        &self,
        path: &str,
        range_map: Option<Arc<RangeMap>>,
    ) -> Result<(), FsException> {
        self.root.write().find_file_mut(path)?.range_map = range_map;
        Ok(())
    }

    /// Sets the timestamp of the file or directory at `path`, the current time if `timestamp`
    /// is zero.
    pub fn set_timestamp(&self, path: &str, timestamp: u64) -> Result<(), FsException> {
        let timestamp = if timestamp > 0 {
            timestamp
        } else {
            current_timestamp()
        };
        let mut root = self.root.write();
        if segments(path).next().is_none() {
            root.timestamp = timestamp;
            return Ok(());
        }
        let (parent, name) = split_filename_and_parent(path)?;
        match root.find_dir_mut(parent, false)?.children.get_mut(name) {
            Some(FsItem::Dir(dir)) => dir.timestamp = timestamp,
            Some(FsItem::File(file)) => file.timestamp = timestamp,
            None => return Err(FsException::ItemNotFound(path.to_owned())),
        }
        Ok(())
    }

    pub fn create_directory_if_not_exists(&self, path: &str) -> Result<(), FsException> {
        let (parent_name, name) = split_filename_and_parent(path)?;
        let mut root = self.root.write();
        let parent = root.find_dir_mut(parent_name, false)?;
        match parent.children.get(name) {
            Some(FsItem::Dir(_)) => Ok(()),
            Some(FsItem::File(_)) => Err(FsException::ItemIsNotADirectory(path.to_owned())),
            None => parent.add_child(FsItem::Dir(FsDir::new(name)), true, false),
        }
    }

    /// Puts `dir` at `path`, e.g. to load a previously saved subtree.
    pub fn set_directory(
        &self,
        path: &str,
        mut dir: FsDir,
        override_: bool,
    ) -> Result<(), FsException> {
        let (parent_name, name) = split_filename_and_parent(path)?;
        let mut root = self.root.write();
        let parent = root.find_dir_mut(parent_name, false)?;
        dir.name = name.into();
        parent.add_child(FsItem::Dir(dir), true, override_)
    }

    /// Moves the file at `from` to `to`, creating the missing directories of `to`. The file
    /// keeps its content, range map and timestamp.
    pub fn move_file(&self, from: &str, to: &str) -> Result<(), FsException> {
        let (from_parent, from_name) = split_filename_and_parent(from)?;
        let (to_parent, to_name) = split_filename_and_parent(to)?;
        if to_name.is_empty() {
            return Err(FsException::IllegalPath(to.to_owned()));
        }
        let mut root = self.root.write();
        let mut file = match root
            .find_dir_mut(from_parent, false)?
            .children
            .get(from_name)
        {
            Some(FsItem::File(file)) => file.clone(),
            Some(FsItem::Dir(_)) => return Err(FsException::ItemIsADirectory(from.to_owned())),
            None => return Err(FsException::ItemNotFound(from.to_owned())),
        };
        if root.find(to).is_some() {
            return Err(FsException::ItemAlreadyExists(to.to_owned()));
        }
        root.find_dir_mut(from_parent, false)?
            .remove_child(from_name, true);
        file.name = to_name.into();
        root.find_dir_mut(to_parent, true)?
            .add_child(FsItem::File(file), true, false)
    }

    /// Deletes the file or directory at `path`. Does nothing if its parent does not exist.
    pub fn delete_file(&self, path: &str) -> Result<(), FsException> {
        let (parent_name, name) = split_filename_and_parent(path)?;
        let mut root = self.root.write();
        match root.find_dir_mut(parent_name, false) {
            Ok(parent) => {
                parent.remove_child(name, true);
                Ok(())
            }
            Err(FsException::ItemNotFound(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn clean_directory_if_exists(&self, path: &str, bump: bool) -> Result<(), FsException> {
        let mut root = self.root.write();
        match root.find_dir_mut(path, false) {
            Ok(dir) => {
                dir.clear(bump);
                Ok(())
            }
            Err(FsException::ItemNotFound(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// All expansion files of `crate_id` in the project content root, by file name.
    pub fn collect_existing_files(
        &self,
        content_root: &str,
        crate_id: CratePersistentId,
    ) -> IndexMap<SmolStr, String> {
        let crate_path = format!("{content_root}/{}", crate_id.0);
        let root = self.root.read();
        let Some(crate_dir) = root.find(&crate_path).and_then(FsItem::as_dir) else {
            return IndexMap::new();
        };
        let mut files = IndexMap::new();
        // first level directories / second level directories / actual files
        for first in crate_dir.children().filter_map(FsItem::as_dir) {
            for second in first.children().filter_map(FsItem::as_dir) {
                for file in second.children().filter_map(FsItem::as_file) {
                    let path = format!("{crate_path}/{}/{}/{}", first.name, second.name, file.name);
                    files.insert(file.name.clone(), path);
                }
            }
        }
        files
    }
}

/// A set of expansion file changes applied atomically to the database and the
/// [`MacroExpansionFileSystem`] by [`MacroExpansionVfsBatch::apply_to_db`].
///
/// Files whose content hash and range map are unchanged are not rewritten.
pub struct MacroExpansionVfsBatch<'a> {
    fs: &'a MacroExpansionFileSystem,
    content_root: String,
    change: Change,
    ops: Vec<BatchOp>,
}

#[derive(Debug)]
enum BatchOp {
    Write {
        path: String,
        length: u32,
        content_hash: HashCode,
        range_map: Option<Arc<RangeMap>>,
    },
    Delete {
        path: String,
    },
    Move {
        from: String,
        to: String,
    },
}

impl<'a> MacroExpansionVfsBatch<'a> {
    pub fn new(
        fs: &'a MacroExpansionFileSystem,
        content_root: impl Into<String>,
    ) -> MacroExpansionVfsBatch<'a> {
        MacroExpansionVfsBatch {
            fs,
            content_root: content_root.into(),
            change: Change::new(),
            ops: Vec::new(),
        }
    }

    pub fn content_root(&self) -> &str {
        &self.content_root
    }

    pub fn has_changes(&self) -> bool {
        !self.ops.is_empty()
    }

    /// Creates the expansion file `expansion_name` of `crate_id`, returning its path.
    pub fn create_file_for_crate(
        &mut self,
        crate_id: CratePersistentId,
        expansion_name: &str,
        content: &str,
        range_map: Option<RangeMap>,
    ) -> String {
        let path = format!("{}/{}", crate_id.0, expansion_name_to_path(expansion_name));
        self.create_file(&path, content, range_map)
    }

    /// Creates or replaces the file at `relative_path` in the content root, returning its path.
    pub fn create_file(
        &mut self,
        relative_path: &str,
        content: &str,
        range_map: Option<RangeMap>,
    ) -> String {
        let path = format!("{}/{relative_path}", self.content_root);
        self.write(path.clone(), content, range_map.map(Arc::new));
        path
    }

    /// Rewrites the content of the existing file at `path`, keeping its range map.
    pub fn write_file(&mut self, path: &str, content: &str) {
        let range_map = self.fs.range_map(path);
        self.write(path.to_owned(), content, range_map);
    }

    pub fn delete_file(&mut self, path: &str) {
        self.change.delete_macro_expansion(path);
        self.ops.push(BatchOp::Delete {
            path: path.to_owned(),
        });
    }

    /// Moves the existing file at `from` to `to` (both in the content root) and replaces its
    /// content and range map.
    pub fn move_file(&mut self, from: &str, to: &str, content: &str, range_map: Option<RangeMap>) {
        self.change.delete_macro_expansion(from);
        self.change.write_macro_expansion(to, content);
        self.ops.push(BatchOp::Move {
            from: from.to_owned(),
            to: to.to_owned(),
        });
        self.ops.push(BatchOp::Write {
            path: to.to_owned(),
            length: content.len() as u32,
            content_hash: HashCode::compute(content),
            range_map: range_map.map(Arc::new),
        });
    }

    fn write(&mut self, path: String, content: &str, range_map: Option<Arc<RangeMap>>) {
        let content_hash = HashCode::compute(content);
        let existing = self.fs.file(&path);
        let same_content = existing
            .as_ref()
            .is_some_and(|it| it.content_hash == content_hash);
        if same_content && existing.is_some_and(|it| it.range_map == range_map) {
            return;
        }
        if !same_content {
            self.change.write_macro_expansion(&path, content);
        }
        self.ops.push(BatchOp::Write {
            path,
            length: content.len() as u32,
            content_hash,
            range_map,
        });
    }

    /// Applies the batch in a write transaction. Must not be called while holding a
    /// `DbSnapshot`.
    pub fn apply_to_db(self, db: &RoverDb) -> Result<AppliedChange, ChangeError> {
        if !self.has_changes() {
            return Ok(AppliedChange {
                revision: db.revisions().global_rev(),
                ..AppliedChange::default()
            });
        }
        let applied = db.apply_change(self.change)?;
        for op in self.ops {
            let result = match op {
                BatchOp::Write {
                    path,
                    length,
                    content_hash,
                    range_map,
                } => match self.fs.file(&path) {
                    Some(_) => self
                        .fs
                        .set_file_content(&path, length, content_hash)
                        .and_then(|()| self.fs.write_range_map(&path, range_map)),
                    None => {
                        // A directory may be replaced with a file
                        let _ = self.fs.delete_file(&path);
                        self.fs
                            .create_file(&path, length, content_hash, range_map, true)
                    }
                },
                BatchOp::Delete { path } => self.fs.delete_file(&path),
                BatchOp::Move { from, to } => self.fs.move_file(&from, &to),
            };
            if let Err(error) = result {
                tracing::error!("Failed to update the macro expansion file system: {error}");
            }
        }
        self.fs.modification_tracker.increment();
        Ok(applied)
    }
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;

    use super::*;
    use crate::macros::range_map::MappedTextRange;

    fn range_map(len: u32) -> RangeMap {
        RangeMap::from_range(MappedTextRange::new(0, 0, len))
    }

    #[test]
    fn path_layout() {
        assert_eq!(expansion_name_to_path("abcdef_1_7.rs"), "a/b/abcdef_1_7.rs");
        assert_eq!(
            macro_expansion_content_root("p1"),
            "/rust_expanded_macros/p1"
        );
    }

    #[test]
    fn file_tree_operations() {
        let fs = MacroExpansionFileSystem::new();
        let hash = HashCode::compute("a");
        assert_eq!(
            fs.create_file("/r/p/1/a/b/x.rs", 1, hash, None, false),
            Err(FsException::ItemNotFound("/r/p/1/a/b".to_owned()))
        );
        fs.create_file("/r/p/1/a/b/x.rs", 1, hash, None, true)
            .unwrap();
        assert!(fs.exists("/r/p/1/a/b/x.rs"));
        assert!(fs.is_directory("/r/p/1/a"));
        assert!(!fs.is_directory("/r/p/1/a/b/x.rs"));
        assert!(matches!(
            fs.create_file("/r/p/1/a/b/x.rs", 1, hash, None, true),
            Err(FsException::ItemAlreadyExists(_))
        ));
        assert_eq!(
            fs.create_file("/r/p/1/a/b/x.rs/y.rs", 1, hash, None, true),
            Err(FsException::ItemIsNotADirectory(
                "/r/p/1/a/b/x.rs".to_owned()
            ))
        );
        assert_eq!(fs.list("/r/p/1/a/b"), ["x.rs"]);

        let ts = fs.timestamp("/r/p/1/a/b/x.rs").unwrap();
        fs.set_file_content("/r/p/1/a/b/x.rs", 2, HashCode::compute("bb"))
            .unwrap();
        assert_eq!(fs.length("/r/p/1/a/b/x.rs"), Some(2));
        assert!(fs.timestamp("/r/p/1/a/b/x.rs").unwrap() > ts);
        assert_eq!(
            fs.set_file_content("/r/p/1/a", 2, hash),
            Err(FsException::ItemIsADirectory("/r/p/1/a".to_owned()))
        );

        fs.write_range_map("/r/p/1/a/b/x.rs", Some(Arc::new(range_map(2))))
            .unwrap();
        assert_eq!(
            fs.range_map("/r/p/1/a/b/x.rs").as_deref(),
            Some(&range_map(2))
        );

        assert_eq!(
            fs.collect_existing_files("/r/p", CratePersistentId(1)),
            IndexMap::from([(SmolStr::new("x.rs"), "/r/p/1/a/b/x.rs".to_owned())])
        );

        let snapshot = fs.get_directory("/r/p").unwrap();
        fs.clean_directory_if_exists("/r/p", true).unwrap();
        assert!(fs.list("/r/p").is_empty());
        fs.set_directory("/r/p", snapshot, true).unwrap();
        assert!(fs.exists("/r/p/1/a/b/x.rs"));

        fs.delete_file("/r/p/1").unwrap();
        assert!(!fs.exists("/r/p/1/a/b/x.rs"));
        fs.delete_file("/missing/dir/x.rs").unwrap();
        fs.create_directory_if_not_exists("/r/q").unwrap();
        fs.create_directory_if_not_exists("/r/q").unwrap();
        assert!(fs.is_directory("/r/q"));
        assert_eq!(
            fs.create_directory_if_not_exists("no_slash"),
            Err(FsException::IllegalPath("no_slash".to_owned()))
        );
    }

    #[test]
    fn batch_writes_overlay_and_deduplicates_by_content_hash() {
        let db = RoverDb::new();
        let fs = MacroExpansionFileSystem::new();
        let root = macro_expansion_content_root("proj");

        let mut batch = MacroExpansionVfsBatch::new(&fs, root.clone());
        let path = batch.create_file_for_crate(
            CratePersistentId(3),
            "abc_1_9.rs",
            "struct S;",
            Some(range_map(9)),
        );
        assert_eq!(path, "/rust_expanded_macros/proj/3/a/b/abc_1_9.rs");
        assert!(batch.has_changes());
        let applied = batch.apply_to_db(&db).unwrap();
        assert_eq!(applied.changed_files.len(), 1);
        assert_eq!(fs.modification_tracker().get(), 1);

        let file_id = db.macro_overlay().file_id(db.vfs(), &path).unwrap();
        assert_eq!(&*db.file_text(file_id).unwrap(), "struct S;");
        assert_eq!(db.file_path(file_id), Some(VfsPath::new_macro(&path)));
        assert_eq!(fs.length(&path), Some(9));
        assert_eq!(fs.range_map(&path).as_deref(), Some(&range_map(9)));

        // Same content and ranges: nothing to do
        let mut batch = MacroExpansionVfsBatch::new(&fs, root.clone());
        batch.create_file_for_crate(
            CratePersistentId(3),
            "abc_1_9.rs",
            "struct S;",
            Some(range_map(9)),
        );
        assert!(!batch.has_changes());

        // Same content, new ranges: only the attribute changes
        let mut batch = MacroExpansionVfsBatch::new(&fs, root.clone());
        batch.create_file_for_crate(
            CratePersistentId(3),
            "abc_1_9.rs",
            "struct S;",
            Some(range_map(3)),
        );
        assert!(batch.has_changes());
        let revision = db.revisions().global_rev();
        let applied = batch.apply_to_db(&db).unwrap();
        assert!(applied.changed_files.is_empty());
        assert_eq!(applied.revision, revision);
        assert_eq!(fs.range_map(&path).as_deref(), Some(&range_map(3)));

        // New content
        let mut batch = MacroExpansionVfsBatch::new(&fs, root.clone());
        batch.write_file(&path, "struct T;");
        batch.apply_to_db(&db).unwrap();
        assert_eq!(&*db.file_text(file_id).unwrap(), "struct T;");
        assert_eq!(fs.content_hash(&path), Some(HashCode::compute("struct T;")));
        assert_eq!(fs.range_map(&path).as_deref(), Some(&range_map(3)));

        // Deletion of a whole crate directory
        let mut batch = MacroExpansionVfsBatch::new(&fs, root.clone());
        batch.delete_file(&format!("{root}/3"));
        let applied = batch.apply_to_db(&db).unwrap();
        assert_eq!(applied.deleted_files, [file_id]);
        assert!(!fs.exists(&path));
        assert!(db.macro_overlay().is_empty());
    }
}
