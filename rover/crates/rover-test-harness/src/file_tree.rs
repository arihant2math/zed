//! Ported from intellij-rust: src/test/kotlin/org/rust/FileTree.kt

use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use regex::Regex;
use rover_base::ids::FileId;
use rover_base::vfs::{Vfs, VfsPath};
use rover_db::{Change, RoverDb};

use crate::fixture::TestFixture;
use crate::harness::{ResolveFile, check_resolved_file};
use crate::hooks::{ResolveOutcome, expect_hook};
use crate::markers::{
    find_single_line_marker, has_caret_marker, has_selection_marker, replace_caret_marker,
};
use crate::util::{convert_line_separators, trim_indent};

/// An entry of a [`FileTree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A file; `None` text means an existing file whose contents are not checked.
    File(Option<String>),
    Directory(Directory),
    Symlink(String),
}

/// A directory of a [`FileTree`], children in insertion order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Directory {
    pub children: IndexMap<String, Entry>,
}

/// A tree of files to create in a test project or to compare a project with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileTree {
    pub root: Directory,
}

/// Builds a [`FileTree`] in code, `fileTree { ... }`.
#[derive(Debug, Default)]
pub struct FileTreeBuilder {
    directory: IndexMap<String, Entry>,
}

impl FileTreeBuilder {
    #[track_caller]
    pub fn dir(&mut self, name: &str, build: impl FnOnce(&mut FileTreeBuilder)) -> &mut Self {
        assert!(!name.contains('/'), "Bad directory name `{name}`");
        let mut builder = FileTreeBuilder::default();
        build(&mut builder);
        self.directory
            .insert(name.to_owned(), Entry::Directory(builder.into_directory()));
        self
    }

    #[track_caller]
    pub fn dir_tree(&mut self, name: &str, tree: FileTree) -> &mut Self {
        assert!(!name.contains('/'), "Bad directory name `{name}`");
        self.directory
            .insert(name.to_owned(), Entry::Directory(tree.root));
        self
    }

    /// A file with `code` (trimmed with `trimIndent`), or an unchecked file for `None`.
    #[track_caller]
    pub fn file(&mut self, name: &str, code: Option<&str>) -> &mut Self {
        assert!(!name.contains('/'), "Bad file name `{name}`");
        self.directory
            .insert(name.to_owned(), Entry::File(code.map(trim_indent)));
        self
    }

    pub fn rust(&mut self, name: &str, code: &str) -> &mut Self {
        self.file(name, Some(code))
    }

    pub fn toml(&mut self, name: &str, code: &str) -> &mut Self {
        self.file(name, Some(code))
    }

    pub fn symlink(&mut self, name: &str, target_path: &str) -> &mut Self {
        self.directory
            .insert(name.to_owned(), Entry::Symlink(target_path.to_owned()));
        self
    }

    fn into_directory(self) -> Directory {
        Directory {
            children: self.directory,
        }
    }
}

/// `fileTree { ... }`.
pub fn file_tree(build: impl FnOnce(&mut FileTreeBuilder)) -> FileTree {
    let mut builder = FileTreeBuilder::default();
    build(&mut builder);
    FileTree {
        root: builder.into_directory(),
    }
}

/// `fileTreeFromText` with `//- path` separators.
#[track_caller]
pub fn file_tree_from_text(text: &str) -> FileTree {
    file_tree_from_text_with_prefix(text, "//")
}

/// The files below the test data directory `path` as a tree, for `copyDirectoryToProject` and
/// `PlatformTestUtil.assertDirectoriesEqual`; children are sorted by name.
#[track_caller]
pub fn file_tree_from_directory(path: &Path) -> FileTree {
    #[track_caller]
    fn go(path: &Path) -> Directory {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
            .map(|entry| {
                entry
                    .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
                    .path()
            })
            .collect();
        entries.sort();
        let children = entries
            .into_iter()
            .map(|entry| {
                let name = entry
                    .file_name()
                    .and_then(|it| it.to_str())
                    .unwrap_or_else(|| panic!("bad file name {}", entry.display()))
                    .to_owned();
                let child = if entry.is_dir() {
                    Entry::Directory(go(&entry))
                } else {
                    let text = std::fs::read_to_string(&entry)
                        .unwrap_or_else(|error| panic!("cannot read {}: {error}", entry.display()));
                    Entry::File(Some(convert_line_separators(&text)))
                };
                (name, child)
            })
            .collect();
        Directory { children }
    }
    FileTree { root: go(path) }
}

/// `fileTreeFromText`: splits `text` at `<comment_prefix>- path/to/file` lines into files,
/// each trimmed with `trimIndent`.
#[track_caller]
pub fn file_tree_from_text_with_prefix(text: &str, comment_prefix: &str) -> FileTree {
    let separator = Regex::new(&format!(
        r"(?m)^\s*{}- (\S+)\s*$",
        regex::escape(comment_prefix)
    ))
    .expect("invariant: a valid separator regex");
    let file_names: Vec<&str> = separator
        .captures_iter(text)
        .map(|it| it.get(1).expect("invariant: group 1 exists").as_str())
        .collect();
    let mut pieces = separator.split(text);
    let first = pieces.next().unwrap_or_default();
    assert!(
        first.trim().is_empty(),
        "Have you placed `{comment_prefix}- filename.rs` markers?"
    );
    let file_texts: Vec<String> = pieces.map(trim_indent).collect();
    assert_eq!(
        file_names.len(),
        file_texts.len(),
        "Have you placed `{comment_prefix}- filename.rs` markers?"
    );

    let mut root = Directory::default();
    for (path, contents) in file_names.into_iter().zip(file_texts) {
        let segments: Vec<&str> = path.split('/').collect();
        fill(&mut root, &segments, contents);
    }
    FileTree { root }
}

#[track_caller]
fn fill(dir: &mut Directory, path: &[&str], contents: String) {
    let name = path[0];
    if path.len() == 1 {
        dir.children
            .insert(name.to_owned(), Entry::File(Some(contents)));
        return;
    }
    let child = dir
        .children
        .entry(name.to_owned())
        .or_insert_with(|| Entry::Directory(Directory::default()));
    let Entry::Directory(child) = child else {
        panic!("`{name}` is both a file and a directory");
    };
    fill(child, &path[1..], contents);
}

impl FileTree {
    /// Writes the tree below `root` in one change, `FileTree.create`.
    #[track_caller]
    pub fn create(&self, db: &RoverDb, root: &VfsPath) -> TestProject {
        let mut change = Change::new();
        let mut project = TestProject {
            root: root.clone(),
            files: Vec::new(),
            files_with_caret: Vec::new(),
            files_with_selection: Vec::new(),
        };
        let mut directories = Vec::new();
        go(
            db,
            &self.root,
            root,
            "",
            &mut change,
            &mut project,
            &mut directories,
        );
        for directory in directories {
            db.vfs()
                .create_directory(&directory)
                .unwrap_or_else(|error| panic!("cannot create {directory}: {error}"));
        }
        db.apply_change(change)
            .unwrap_or_else(|error| panic!("cannot create the file tree: {error}"));
        project
    }

    /// Checks that the files below `base` are exactly those of the tree.
    #[track_caller]
    pub fn assert_equals(&self, db: &RoverDb, base: &VfsPath) {
        self.assert_files(db, base, true);
    }

    /// Checks that the files of the tree exist below `base` with the given texts.
    #[track_caller]
    pub fn assert_contains(&self, db: &RoverDb, base: &VfsPath) {
        self.assert_files(db, base, false);
    }

    #[track_caller]
    fn assert_files(&self, db: &RoverDb, base: &VfsPath, fail_on_extra_children: bool) {
        fn go(
            db: &RoverDb,
            expected: &Directory,
            actual: &VfsPath,
            base: &VfsPath,
            fail_on_extra_children: bool,
        ) {
            let vfs = db.vfs();
            let actual_children: Vec<(String, VfsPath)> = vfs
                .file_id(actual)
                .map(|id| vfs.children(id))
                .unwrap_or_default()
                .into_iter()
                .filter_map(|id| vfs.path(id))
                .filter(|path| vfs.find_file(path).is_some())
                .map(|path| (path.name().to_owned(), path))
                .collect();
            let mut expected_names: Vec<&str> =
                expected.children.keys().map(String::as_str).collect();
            let mut actual_names: Vec<&str> = actual_children
                .iter()
                .map(|(name, _)| name.as_str())
                .collect();
            expected_names.sort_unstable();
            actual_names.sort_unstable();
            let relative_path = actual.relative_to(base).unwrap_or_default();
            if fail_on_extra_children {
                assert!(
                    expected_names == actual_names,
                    "Mismatch in directory /{relative_path}\nexpected: {expected_names:?}\nactual: {actual_names:?}"
                );
            } else {
                let missing: Vec<&&str> = expected_names
                    .iter()
                    .filter(|it| !actual_names.contains(it))
                    .collect();
                assert!(
                    missing.is_empty(),
                    "Missing entries at /{relative_path}\nexpected: {expected_names:?}\nactual: {actual_names:?}"
                );
            }
            for (name, entry) in &expected.children {
                let (_, path) = actual_children
                    .iter()
                    .find(|(actual_name, _)| actual_name == name)
                    .expect("invariant: checked above");
                match entry {
                    Entry::File(text) => {
                        let file_id = vfs.file_id(path).expect("invariant: a listed file");
                        assert!(!vfs.is_directory(file_id), "`{path}` is a directory");
                        if let Some(text) = text {
                            let actual_text = db
                                .file_text(file_id)
                                .map(|it| convert_line_separators(&it))
                                .unwrap_or_default();
                            assert_eq!(
                                text.trim_end(),
                                actual_text.trim_end(),
                                "contents of {path} differ"
                            );
                        }
                    }
                    Entry::Directory(directory) => {
                        go(db, directory, path, base, fail_on_extra_children)
                    }
                    Entry::Symlink(_) => panic!("Symlink comparison is not supported!"),
                }
            }
        }
        go(db, &self.root, base, base, fail_on_extra_children);
    }

    /// All files of the tree with their paths relative to the root, in tree order.
    pub fn files(&self) -> Vec<(String, Option<&str>)> {
        fn go<'a>(dir: &'a Directory, prefix: &str, out: &mut Vec<(String, Option<&'a str>)>) {
            for (name, entry) in &dir.children {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                };
                match entry {
                    Entry::File(text) => out.push((path, text.as_deref())),
                    Entry::Directory(child) => go(child, &path, out),
                    Entry::Symlink(_) => {}
                }
            }
        }
        let mut out = Vec::new();
        go(&self.root, "", &mut out);
        out
    }
}

#[track_caller]
fn go(
    db: &RoverDb,
    dir: &Directory,
    root: &VfsPath,
    prefix: &str,
    change: &mut Change,
    project: &mut TestProject,
    directories: &mut Vec<VfsPath>,
) {
    for (name, entry) in &dir.children {
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let path = root.join(&relative);
        match entry {
            Entry::File(text) => {
                let Some(text) = text else {
                    save_text(db, change, path, "");
                    continue;
                };
                save_text(db, change, path, &replace_caret_marker(text));
                project.files.push(relative.clone());
                if has_caret_marker(text) || text.contains("//^") || text.contains("#^") {
                    project.files_with_caret.push(relative.clone());
                }
                if has_selection_marker(text) {
                    project.files_with_selection.push(relative);
                }
            }
            Entry::Directory(child) => {
                if child.children.is_empty() {
                    directories.push(path);
                }
                go(db, child, root, &relative, change, project, directories);
            }
            Entry::Symlink(target) => {
                let Some(local) = root.as_local() else {
                    panic!("Symlinks are available only in LocalFileSystem");
                };
                let link = local.join(&relative);
                let target_path = link
                    .parent()
                    .map(|parent| parent.join(target))
                    .unwrap_or_else(|| target.into());
                symlink(target_path.as_std_path(), link.as_std_path())
                    .unwrap_or_else(|error| panic!("cannot create symlink {link}: {error}"));
                change.reload_file(path);
            }
        }
    }
}

/// `VfsUtil.saveText`: local files are written to disk, like IntelliJ saving the document.
#[track_caller]
fn save_text(db: &RoverDb, change: &mut Change, path: VfsPath, text: &str) {
    if path.is_local() {
        db.vfs()
            .write_file(&path, text)
            .unwrap_or_else(|error| panic!("cannot write {path}: {error}"));
        change.reload_file(path);
    } else {
        change.set_file_text(path, text);
    }
}

#[cfg(unix)]
fn symlink(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn symlink(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

/// The files created from a [`FileTree`], `TestProject`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestProject {
    pub root: VfsPath,
    /// Paths of the created files relative to the root.
    pub files: Vec<String>,
    files_with_caret: Vec<String>,
    files_with_selection: Vec<String>,
}

impl TestProject {
    /// The file with a caret or `//^` marker.
    #[track_caller]
    pub fn file_with_caret(&self) -> &str {
        match self.files_with_caret.as_slice() {
            [single] => single,
            [] => panic!("Please, add `/*caret*/` or `<caret>` marker to some file"),
            many => panic!("More than one file with carets found: {many:?}"),
        }
    }

    pub fn has_file_with_caret(&self) -> bool {
        self.files_with_caret.len() == 1
    }

    #[track_caller]
    pub fn file_with_caret_or_selection(&self) -> &str {
        match self.files_with_caret.as_slice() {
            [single] => single,
            _ => self.file_with_selection(),
        }
    }

    #[track_caller]
    pub fn file_with_selection(&self) -> &str {
        match self.files_with_selection.as_slice() {
            [single] => single,
            other => panic!("Expected a single file with selection, found {other:?}"),
        }
    }

    pub fn files_with_caret(&self) -> &[String] {
        &self.files_with_caret
    }

    /// The path of `relative` in the project.
    pub fn path(&self, relative: &str) -> VfsPath {
        self.root.join(relative)
    }

    /// The id of an existing file or directory of the project, `TestProject.file`.
    #[track_caller]
    pub fn file(&self, vfs: &Vfs, relative: &str) -> FileId {
        let path = self.path(relative);
        vfs.find_file(&path)
            .map(|it| it.file_id())
            .unwrap_or_else(|| panic!("Can't find `{relative}`"))
    }
}

/// The expectations of [`TestProject::check_reference_is_resolved`] besides resolving at all.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResolveExpectation<'a> {
    pub should_not_resolve: bool,
    /// The package of the target, as `name version`.
    pub to_crate: Option<&'a str>,
    /// The file of the target, as checked by [`check_resolved_file`].
    pub to_file: Option<&'a str>,
}

impl<'a> ResolveExpectation<'a> {
    pub const RESOLVED: ResolveExpectation<'static> = ResolveExpectation {
        should_not_resolve: false,
        to_crate: None,
        to_file: None,
    };

    pub const UNRESOLVED: ResolveExpectation<'static> = ResolveExpectation {
        should_not_resolve: true,
        to_crate: None,
        to_file: None,
    };

    pub fn to_crate(to_crate: &'a str) -> ResolveExpectation<'a> {
        ResolveExpectation {
            to_crate: Some(to_crate),
            ..ResolveExpectation::RESOLVED
        }
    }

    pub fn to_file(to_file: &'a str) -> ResolveExpectation<'a> {
        ResolveExpectation {
            to_file: Some(to_file),
            ..ResolveExpectation::RESOLVED
        }
    }
}

impl TestProject {
    /// `checkReferenceIsResolved<T>(path, shouldNotResolve, toCrate, toFile)`: the reference
    /// of the `psi_class` element (e.g. `RsPath`) at the `//^` marker of `path`, which always
    /// follows macro expansions.
    #[track_caller]
    pub fn check_reference_is_resolved(
        &self,
        fixture: &TestFixture,
        psi_class: &str,
        path: &str,
        expectation: ResolveExpectation<'_>,
    ) {
        let file_id = self.file(fixture.vfs(), path);
        let text = fixture
            .db()
            .file_text(file_id)
            .unwrap_or_else(|| panic!("`{path}` is not a file"));
        let marker = find_single_line_marker(&text, "^", "//");
        assert!(marker.data.is_empty(), "Did not expect marker data");
        let element = expect_hook(fixture.hooks().resolve_reference_of(
            fixture.db(),
            file_id,
            marker.offset,
            psi_class,
            true,
        ))
        .unwrap_or_else(|| panic!("No {psi_class} at the `//^` marker of `{path}`"));
        let text = &element.text;
        let resolved = match element.resolved {
            ResolveOutcome::NoReference => panic!("Failed to get reference for `{text}`"),
            ResolveOutcome::Resolved(resolved) => Some(resolved),
            ResolveOutcome::Unresolved | ResolveOutcome::Ambiguous(_) => None,
        };
        if expectation.should_not_resolve {
            assert!(
                resolved.is_none(),
                "Reference {text} should be unresolved in `{path}`"
            );
            return;
        }
        let Some(resolved) = resolved else {
            panic!("Failed to resolve the reference `{text}` in `{path}`.");
        };
        if let Some(to_crate) = expectation.to_crate {
            let pkg = resolved.package.as_deref().unwrap_or("[nowhere]");
            assert!(
                pkg == to_crate,
                "Expected to be resolved to {to_crate} but actually resolved to {pkg}"
            );
        }
        if let Some(to_file) = expectation.to_file {
            let file = ResolveFile::Containing.of(fixture, &resolved);
            if let Err(message) = check_resolved_file(fixture, &file, to_file) {
                panic!("{message}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"
    //- main.rs
        mod foo;
        fn main() {
            foo::bar();
              //^ foo/mod.rs
        }
    //- foo/mod.rs
        pub fn bar() {}
    //- foo/baz.rs
        /*caret*/
    "#;

    #[test]
    fn parse_text() {
        let tree = file_tree_from_text(TEXT);
        let files = tree.files();
        assert_eq!(
            files,
            vec![
                (
                    "main.rs".to_owned(),
                    Some("mod foo;\nfn main() {\n    foo::bar();\n      //^ foo/mod.rs\n}")
                ),
                ("foo/mod.rs".to_owned(), Some("pub fn bar() {}")),
                ("foo/baz.rs".to_owned(), Some("/*caret*/")),
            ]
        );
    }

    #[test]
    #[should_panic(expected = "Have you placed `//- filename.rs` markers?")]
    fn missing_separators() {
        file_tree_from_text("fn main() {}");
    }

    #[test]
    fn hash_separators() {
        let tree = file_tree_from_text_with_prefix(
            "#- Cargo.toml\n[package]\nname = \"a\"\n#- src/lib.rs\n",
            "#",
        );
        assert_eq!(tree.files().len(), 2);
        assert_eq!(tree.files()[0].1, Some("[package]\nname = \"a\""));
    }

    #[test]
    fn builder() {
        let tree = file_tree(|it| {
            it.toml("Cargo.toml", "\n    [package]\n").dir("src", |it| {
                it.rust("lib.rs", "\n    pub fn f() {}\n")
                    .file("empty.rs", None);
            });
        });
        assert_eq!(
            tree.files(),
            vec![
                ("Cargo.toml".to_owned(), Some("[package]")),
                ("src/lib.rs".to_owned(), Some("pub fn f() {}")),
                ("src/empty.rs".to_owned(), None),
            ]
        );
    }

    #[test]
    fn create_and_compare() {
        let db = RoverDb::new();
        let root = VfsPath::new_memory("/src");
        let project = file_tree_from_text(TEXT).create(&db, &root);
        assert_eq!(project.files, ["main.rs", "foo/mod.rs", "foo/baz.rs"]);
        // `//^` marks main.rs, `/*caret*/` marks baz.rs.
        assert_eq!(project.files_with_caret(), ["main.rs", "foo/baz.rs"]);
        let baz = project.file(db.vfs(), "foo/baz.rs");
        assert_eq!(&*db.file_text(baz).unwrap(), "<caret>");

        file_tree_from_text(&TEXT.replace("/*caret*/", "<caret>")).assert_equals(&db, &root);
        file_tree_from_text("//- foo/mod.rs\npub fn bar() {}").assert_contains(&db, &root);
        let message = crate::util::expect_panic(|| {
            file_tree_from_text("//- foo/mod.rs\npub fn bar() {}").assert_equals(&db, &root)
        });
        assert!(message.starts_with("Mismatch in directory /"), "{message}");
        let message = crate::util::expect_panic(|| {
            file_tree_from_text("//- foo/mod.rs\npub fn baz() {}").assert_contains(&db, &root)
        });
        assert!(message.contains("contents of"), "{message}");
    }

    #[test]
    fn single_caret_file() {
        let db = RoverDb::new();
        let project = file_tree_from_text("//- a.rs\nfn a() {}\n//- b.rs\nfn b() { <caret> }")
            .create(&db, &VfsPath::new_memory("/src"));
        assert_eq!(project.file_with_caret(), "b.rs");
        assert_eq!(project.file_with_caret_or_selection(), "b.rs");
    }
}
