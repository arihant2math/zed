use std::fmt;
use std::sync::{Arc, OnceLock};

use dashmap::DashMap;
use parking_lot::RwLock;
use rover_base::constants::is_rust_file;
use rover_base::ids::FileId;
use rover_base::text::LineIndex;
use rover_base::vfs::VfsPath;
use rover_syntax::parser::{Parse, RsFile, parse_file};
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{TomlFile, parse_toml_file};
use rustc_hash::FxBuildHasher;

use crate::index::SourceRootKind;
use crate::stubs::{
    PersistentStubCache, PrebuiltStubsFn, SharedStubCache, StubBuilderFn, StubTree,
};

/// The language of a file, decided by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    Rust,
    Toml,
    Other,
}

impl FileKind {
    pub fn of(path: &VfsPath) -> FileKind {
        if is_rust_file(path) {
            FileKind::Rust
        } else if path.extension() == Some("toml") {
            FileKind::Toml
        } else {
            FileKind::Other
        }
    }
}

/// The database's view of one file: its text and everything lazily derived from it.
pub struct FileData {
    file_id: FileId,
    path: VfsPath,
    kind: FileKind,
    source_root: SourceRootKind,
    text: Arc<str>,
    indexed: bool,
    ephemeral: bool,
    line_index: OnceLock<Arc<LineIndex>>,
    rust: OnceLock<Parse<RsFile>>,
    toml: OnceLock<TomlFile>,
    stub: OnceLock<Option<Arc<StubTree>>>,
}

impl FileData {
    pub fn new(
        file_id: FileId,
        path: VfsPath,
        source_root: SourceRootKind,
        text: Arc<str>,
    ) -> FileData {
        FileData {
            file_id,
            kind: FileKind::of(&path),
            path,
            source_root,
            text,
            indexed: false,
            ephemeral: false,
            line_index: OnceLock::new(),
            rust: OnceLock::new(),
            toml: OnceLock::new(),
            stub: OnceLock::new(),
        }
    }

    /// A file that exists only in the database: it has no contents in the VFS and is never
    /// indexed. Its `stub` is already known.
    pub(crate) fn new_ephemeral(
        file_id: FileId,
        path: VfsPath,
        source_root: SourceRootKind,
        text: Arc<str>,
        stub: Option<Arc<StubTree>>,
    ) -> FileData {
        let data = FileData {
            ephemeral: true,
            ..FileData::new(file_id, path, source_root, text)
        };
        if stub.is_some() {
            data.set_stub(stub);
        }
        data
    }

    pub fn is_ephemeral(&self) -> bool {
        self.ephemeral
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    pub fn path(&self) -> &VfsPath {
        &self.path
    }

    pub fn kind(&self) -> FileKind {
        self.kind
    }

    pub fn source_root(&self) -> SourceRootKind {
        self.source_root
    }

    pub fn text(&self) -> &Arc<str> {
        &self.text
    }

    /// Whether the file's index entries are up to date. Files loaded on first access are not
    /// indexed until a change reloads them.
    pub fn is_indexed(&self) -> bool {
        self.indexed
    }

    pub(crate) fn mark_indexed(mut self) -> FileData {
        self.indexed = true;
        self
    }

    pub fn line_index(&self) -> Arc<LineIndex> {
        self.line_index
            .get_or_init(|| Arc::new(LineIndex::new(&self.text)))
            .clone()
    }

    pub fn is_ast_loaded(&self) -> bool {
        self.rust.get().is_some() || self.toml.get().is_some()
    }

    pub(crate) fn rust_parse(&self) -> Option<&Parse<RsFile>> {
        if self.kind != FileKind::Rust {
            return None;
        }
        Some(
            self.rust
                .get_or_init(|| parse_file(&self.text, self.file_id)),
        )
    }

    pub(crate) fn toml_file(&self) -> Option<&TomlFile> {
        if self.kind != FileKind::Toml {
            return None;
        }
        Some(
            self.toml
                .get_or_init(|| parse_toml_file(&self.text, self.file_id)),
        )
    }

    pub(crate) fn loaded_rust_tree(&self) -> Option<SyntaxNode> {
        self.rust.get().map(Parse::syntax_node)
    }

    pub(crate) fn set_rust_parse(&self, parse: Parse<RsFile>) {
        let _ = self.rust.set(parse);
    }

    pub(crate) fn set_stub(&self, stub: Option<Arc<StubTree>>) {
        let _ = self.stub.set(stub);
    }

    /// The stub tree of the file if it was built already, or found not to exist.
    pub(crate) fn built_stub(&self) -> Option<Option<Arc<StubTree>>> {
        self.stub.get().cloned()
    }

    /// The stub tree of the file, provided by `prebuilt` or built with `builder` from the loaded
    /// tree or from a parse that is dropped right away. Stubs of files other than macro
    /// expansions are shared through `shared`, and stubs of library files are also persisted
    /// in `persistent`.
    pub(crate) fn stub(
        &self,
        builder: Option<&StubBuilderFn>,
        shared: Option<&SharedStubCache>,
        prebuilt: Option<&PrebuiltStubsFn>,
        persistent: Option<&PersistentStubCache>,
    ) -> Option<Arc<StubTree>> {
        if let Some(stub) = self.stub.get() {
            return stub.clone();
        }
        let builder = builder?;
        if self.kind != FileKind::Rust {
            return None;
        }
        self.stub
            .get_or_init(|| {
                if self.loaded_rust_tree().is_none()
                    && let Some(stub) = prebuilt.and_then(|it| it(&self.path, &self.text))
                {
                    return Some(stub);
                }
                let parse_and_build = || {
                    let root = self
                        .loaded_rust_tree()
                        .unwrap_or_else(|| parse_file(&self.text, self.file_id).syntax_node());
                    builder(self.file_id, &root).map(Arc::new)
                };
                let build = || match persistent {
                    Some(persistent) if self.source_root == SourceRootKind::Library => {
                        persistent.get_or_build(&self.text, parse_and_build)
                    }
                    _ => parse_and_build(),
                };
                match shared {
                    Some(shared) if self.source_root != SourceRootKind::MacroExpansion => {
                        shared.get_or_build(&self.path, &self.text, build)
                    }
                    _ => build(),
                }
            })
            .clone()
    }

    /// A copy sharing everything but the syntax trees.
    fn without_ast(&self) -> FileData {
        FileData {
            file_id: self.file_id,
            path: self.path.clone(),
            kind: self.kind,
            source_root: self.source_root,
            text: self.text.clone(),
            indexed: self.indexed,
            ephemeral: self.ephemeral,
            line_index: self.line_index.clone(),
            rust: OnceLock::new(),
            toml: OnceLock::new(),
            stub: self.stub.clone(),
        }
    }
}

impl fmt::Debug for FileData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileData")
            .field("file_id", &self.file_id)
            .field("path", &self.path)
            .field("kind", &self.kind)
            .field("source_root", &self.source_root)
            .field("len", &self.text.len())
            .field("ast_loaded", &self.is_ast_loaded())
            .finish()
    }
}

/// Decides whether the full syntax tree of a file may be materialized.
pub type AstLoadFilter = Arc<dyn Fn(FileId) -> bool + Send + Sync>;

/// Fails tests that load the syntax tree of a file whose stubs should have sufficed, the
/// equivalent of `PsiManagerEx.setAssertOnFileLoadingFilter`.
#[derive(Default)]
pub struct AstLoadGuard {
    allowed: RwLock<Option<AstLoadFilter>>,
}

impl AstLoadGuard {
    /// Only files accepted by `allowed` may have their syntax tree accessed; `None` allows all.
    pub fn set_filter(&self, allowed: Option<AstLoadFilter>) {
        *self.allowed.write() = allowed;
    }

    pub fn is_allowed(&self, file_id: FileId) -> bool {
        self.allowed
            .read()
            .as_ref()
            .is_none_or(|allowed| allowed(file_id))
    }

    /// Panics if the syntax tree of `file_id` must not be accessed.
    pub fn check(&self, file_id: FileId, path: &VfsPath) {
        if !self.is_allowed(file_id) {
            panic!("Access to tree elements not allowed. path='{path}'");
        }
    }
}

impl fmt::Debug for AstLoadGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AstLoadGuard")
            .field("active", &self.allowed.read().is_some())
            .finish()
    }
}

/// All files known to the database.
#[derive(Debug, Default)]
pub struct FileStore {
    files: DashMap<FileId, Arc<FileData>, FxBuildHasher>,
    ast_load_guard: AstLoadGuard,
}

impl FileStore {
    pub fn new() -> FileStore {
        FileStore::default()
    }

    pub fn get(&self, file_id: FileId) -> Option<Arc<FileData>> {
        self.files.get(&file_id).map(|it| it.clone())
    }

    /// Applies `f` to the data of `file_id` without taking a reference to it: shared data of
    /// hot files is accessed by many threads at once.
    pub fn with<R>(&self, file_id: FileId, f: impl FnOnce(&FileData) -> R) -> Option<R> {
        self.files.get(&file_id).map(|it| f(&it))
    }

    pub fn contains(&self, file_id: FileId) -> bool {
        self.files.contains_key(&file_id)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn file_ids(&self) -> Vec<FileId> {
        let mut ids: Vec<FileId> = self.files.iter().map(|it| *it.key()).collect();
        ids.sort_unstable();
        ids
    }

    pub fn ast_load_guard(&self) -> &AstLoadGuard {
        &self.ast_load_guard
    }

    pub(crate) fn insert(&self, data: Arc<FileData>) -> Option<Arc<FileData>> {
        self.files.insert(data.file_id, data)
    }

    pub(crate) fn remove(&self, file_id: FileId) -> Option<Arc<FileData>> {
        self.files.remove(&file_id).map(|(_, data)| data)
    }

    /// Inserts `data` unless the file is already known, returning the stored data.
    pub(crate) fn get_or_insert(&self, data: FileData) -> Arc<FileData> {
        self.files
            .entry(data.file_id)
            .or_insert_with(|| Arc::new(data))
            .clone()
    }

    /// The parsed Rust file, subject to the [`AstLoadGuard`].
    pub fn parse_rust(&self, file_id: FileId) -> Option<Parse<RsFile>> {
        let data = self.get(file_id)?;
        if data.kind() != FileKind::Rust {
            return None;
        }
        self.ast_load_guard.check(file_id, data.path());
        data.rust_parse().cloned()
    }

    /// The parsed TOML file, subject to the [`AstLoadGuard`].
    pub fn parse_toml(&self, file_id: FileId) -> Option<TomlFile> {
        let data = self.get(file_id)?;
        if data.kind() != FileKind::Toml {
            return None;
        }
        self.ast_load_guard.check(file_id, data.path());
        data.toml_file().cloned()
    }

    pub fn is_ast_loaded(&self, file_id: FileId) -> bool {
        self.get(file_id).is_some_and(|data| data.is_ast_loaded())
    }

    /// Drops the syntax trees of `file_id`, keeping its text and stubs.
    pub fn unload_ast(&self, file_id: FileId) {
        if let Some(mut data) = self.files.get_mut(&file_id)
            && data.is_ast_loaded()
        {
            *data = Arc::new(data.without_ast());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{self, AssertUnwindSafe};

    use super::*;

    fn store_with(path: &str, text: &str) -> (FileStore, FileId) {
        let store = FileStore::new();
        let file_id = FileId(1);
        store.insert(Arc::new(FileData::new(
            file_id,
            VfsPath::new_memory(path),
            SourceRootKind::Workspace,
            text.into(),
        )));
        (store, file_id)
    }

    #[test]
    fn lazy_trees() {
        let (store, file) = store_with("/main.rs", "fn main() {}\n");
        assert!(!store.is_ast_loaded(file));
        let parse = store.parse_rust(file).unwrap();
        assert_eq!(parse.syntax_node().text(), "fn main() {}\n");
        assert_eq!(parse.syntax_node().file_id(), Some(file));
        assert!(store.is_ast_loaded(file));
        assert!(store.parse_toml(file).is_none());
        assert_eq!(store.get(file).unwrap().line_index().line_count(), 2);
        store.unload_ast(file);
        assert!(!store.is_ast_loaded(file));

        let (store, file) = store_with("/Cargo.toml", "[package]\nname = \"a\"\n");
        assert!(store.parse_rust(file).is_none());
        assert_eq!(store.parse_toml(file).unwrap().tables().count(), 1);
    }

    #[test]
    fn ast_load_guard() {
        let (store, file) = store_with("/lib.rs", "struct S;");
        store
            .ast_load_guard()
            .set_filter(Some(Arc::new(move |it| it != file)));
        let result = panic::catch_unwind(AssertUnwindSafe(|| store.parse_rust(file)));
        let message = *result.unwrap_err().downcast::<String>().unwrap();
        assert_eq!(
            message,
            "Access to tree elements not allowed. path='memory:///lib.rs'"
        );
        assert!(!store.is_ast_loaded(file));
        store.ast_load_guard().set_filter(None);
        assert!(store.parse_rust(file).is_some());
    }
}
