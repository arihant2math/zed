use std::fmt;

use camino::{Utf8Component, Utf8Path, Utf8PathBuf};

const FILE_SCHEME: &str = "file://";
const MEMORY_SCHEME: &str = "memory://";
const MACRO_SCHEME: &str = "macro://";

/// A normalized path in one of the file systems backing the [`Vfs`](super::Vfs).
///
/// Local paths are lexically normalized (`.` and `..` components are resolved without touching
/// the disk). In-memory and macro expansion paths are always absolute, `/`-separated and
/// normalized the same way.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VfsPath {
    /// A file on the local disk, possibly shadowed by an unsaved buffer overlay.
    Local(Utf8PathBuf),
    /// A file of the in-memory file system used by unit tests and scratch buffers.
    Memory(String),
    /// A file of the macro expansion file system (`macro://...`).
    Macro(String),
}

impl VfsPath {
    pub fn new_local(path: impl AsRef<Utf8Path>) -> VfsPath {
        VfsPath::Local(normalize_local(path.as_ref()))
    }

    pub fn new_memory(path: &str) -> VfsPath {
        VfsPath::Memory(normalize_virtual(path))
    }

    pub fn new_macro(path: &str) -> VfsPath {
        VfsPath::Macro(normalize_virtual(path))
    }

    /// Parses a `file://`, `memory://` or `macro://` URL; anything else is a local path.
    pub fn parse(url_or_path: &str) -> VfsPath {
        if let Some(path) = url_or_path.strip_prefix(MACRO_SCHEME) {
            VfsPath::new_macro(path)
        } else if let Some(path) = url_or_path.strip_prefix(MEMORY_SCHEME) {
            VfsPath::new_memory(path)
        } else if let Some(path) = url_or_path.strip_prefix(FILE_SCHEME) {
            VfsPath::new_local(path)
        } else {
            VfsPath::new_local(url_or_path)
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(self, VfsPath::Local(_))
    }

    pub fn is_memory(&self) -> bool {
        matches!(self, VfsPath::Memory(_))
    }

    pub fn is_macro(&self) -> bool {
        matches!(self, VfsPath::Macro(_))
    }

    pub fn as_local(&self) -> Option<&Utf8Path> {
        match self {
            VfsPath::Local(path) => Some(path),
            VfsPath::Memory(_) | VfsPath::Macro(_) => None,
        }
    }

    /// The path without its scheme.
    pub fn as_str(&self) -> &str {
        match self {
            VfsPath::Local(path) => path.as_str(),
            VfsPath::Memory(path) | VfsPath::Macro(path) => path,
        }
    }

    pub fn url(&self) -> String {
        match self {
            VfsPath::Local(path) => format!("{FILE_SCHEME}{path}"),
            VfsPath::Memory(path) => format!("{MEMORY_SCHEME}{path}"),
            VfsPath::Macro(path) => format!("{MACRO_SCHEME}{path}"),
        }
    }

    /// The last path segment, or an empty string for a root.
    pub fn name(&self) -> &str {
        match self {
            VfsPath::Local(path) => path.file_name().unwrap_or(""),
            VfsPath::Memory(path) | VfsPath::Macro(path) => path
                .rsplit_once('/')
                .map_or(path.as_str(), |(_, name)| name),
        }
    }

    /// The part of the name after the last `.`, matching IntelliJ's `VirtualFile.getExtension`
    /// (so `.gitignore` has the extension `gitignore`).
    pub fn extension(&self) -> Option<&str> {
        let name = self.name();
        name.rfind('.').map(|index| &name[index + 1..])
    }

    pub fn name_without_extension(&self) -> &str {
        let name = self.name();
        name.rfind('.').map_or(name, |index| &name[..index])
    }

    pub fn parent(&self) -> Option<VfsPath> {
        match self {
            VfsPath::Local(path) => path
                .parent()
                .filter(|parent| !parent.as_str().is_empty())
                .map(|parent| VfsPath::Local(parent.to_owned())),
            VfsPath::Memory(path) => virtual_parent(path).map(VfsPath::Memory),
            VfsPath::Macro(path) => virtual_parent(path).map(VfsPath::Macro),
        }
    }

    /// Resolves `relative` against this path. An absolute `relative` replaces the path while
    /// staying in the same file system.
    pub fn join(&self, relative: &str) -> VfsPath {
        match self {
            VfsPath::Local(path) => VfsPath::new_local(path.join(relative)),
            VfsPath::Memory(path) => VfsPath::Memory(join_virtual(path, relative)),
            VfsPath::Macro(path) => VfsPath::Macro(join_virtual(path, relative)),
        }
    }

    /// Whether `base` is this path or one of its ancestors.
    pub fn starts_with(&self, base: &VfsPath) -> bool {
        match (self, base) {
            (VfsPath::Local(path), VfsPath::Local(base)) => path.starts_with(base),
            (VfsPath::Memory(path), VfsPath::Memory(base))
            | (VfsPath::Macro(path), VfsPath::Macro(base)) => {
                virtual_relative_to(path, base).is_some()
            }
            _ => false,
        }
    }

    /// The `/`-separated path of `self` relative to its ancestor `base`.
    pub fn relative_to(&self, base: &VfsPath) -> Option<String> {
        match (self, base) {
            (VfsPath::Local(path), VfsPath::Local(base)) => {
                let relative = path.strip_prefix(base).ok()?;
                let segments: Vec<&str> = relative.components().map(|it| it.as_str()).collect();
                Some(segments.join("/"))
            }
            (VfsPath::Memory(path), VfsPath::Memory(base))
            | (VfsPath::Macro(path), VfsPath::Macro(base)) => {
                virtual_relative_to(path, base).map(str::to_owned)
            }
            _ => None,
        }
    }
}

impl fmt::Display for VfsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VfsPath::Local(path) => f.write_str(path.as_str()),
            VfsPath::Memory(path) => write!(f, "{MEMORY_SCHEME}{path}"),
            VfsPath::Macro(path) => write!(f, "{MACRO_SCHEME}{path}"),
        }
    }
}

impl fmt::Debug for VfsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl From<Utf8PathBuf> for VfsPath {
    fn from(path: Utf8PathBuf) -> VfsPath {
        VfsPath::new_local(path)
    }
}

impl From<&Utf8Path> for VfsPath {
    fn from(path: &Utf8Path) -> VfsPath {
        VfsPath::new_local(path)
    }
}

fn normalize_local(path: &Utf8Path) -> Utf8PathBuf {
    let mut normalized = Utf8PathBuf::new();
    for component in path.components() {
        match component {
            Utf8Component::CurDir => {}
            Utf8Component::ParentDir => match normalized.components().next_back() {
                Some(Utf8Component::Normal(_)) => {
                    normalized.pop();
                }
                Some(Utf8Component::RootDir | Utf8Component::Prefix(_)) => {}
                Some(Utf8Component::ParentDir | Utf8Component::CurDir) | None => {
                    normalized.push("..");
                }
            },
            component => normalized.push(component.as_str()),
        }
    }
    normalized
}

fn normalize_virtual(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            segment => segments.push(segment),
        }
    }
    let mut normalized = String::with_capacity(path.len() + 1);
    for segment in segments {
        normalized.push('/');
        normalized.push_str(segment);
    }
    if normalized.is_empty() {
        normalized.push('/');
    }
    normalized
}

fn virtual_parent(path: &str) -> Option<String> {
    if path == "/" {
        return None;
    }
    let (parent, _) = path.rsplit_once('/')?;
    Some(if parent.is_empty() {
        "/".to_owned()
    } else {
        parent.to_owned()
    })
}

fn join_virtual(base: &str, relative: &str) -> String {
    if relative.starts_with('/') {
        normalize_virtual(relative)
    } else {
        normalize_virtual(&format!("{base}/{relative}"))
    }
}

fn virtual_relative_to<'a>(path: &'a str, base: &str) -> Option<&'a str> {
    if base == "/" {
        return Some(path.trim_start_matches('/'));
    }
    let rest = path.strip_prefix(base)?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix('/')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths() {
        assert_eq!(
            VfsPath::new_memory("src//./a/../main.rs"),
            VfsPath::Memory("/src/main.rs".into())
        );
        assert_eq!(VfsPath::new_memory(""), VfsPath::Memory("/".into()));
        assert_eq!(VfsPath::new_memory("/.."), VfsPath::Memory("/".into()));
        assert_eq!(
            VfsPath::new_local("/foo/./bar/../baz/"),
            VfsPath::Local("/foo/baz".into())
        );
        assert_eq!(VfsPath::new_local("/.."), VfsPath::Local("/".into()));
        assert_eq!(
            VfsPath::new_local("../a/../../b"),
            VfsPath::Local("../../b".into())
        );
    }

    #[test]
    fn parses_urls() {
        assert_eq!(
            VfsPath::parse("macro:///a/b.rs"),
            VfsPath::Macro("/a/b.rs".into())
        );
        assert_eq!(
            VfsPath::parse("memory:///src/lib.rs"),
            VfsPath::Memory("/src/lib.rs".into())
        );
        assert_eq!(
            VfsPath::parse("file:///tmp/x.rs"),
            VfsPath::Local("/tmp/x.rs".into())
        );
        assert_eq!(
            VfsPath::parse("/tmp/x.rs"),
            VfsPath::Local("/tmp/x.rs".into())
        );
        assert_eq!(VfsPath::parse("macro:///a/b.rs").url(), "macro:///a/b.rs");
        assert_eq!(
            VfsPath::new_memory("/src/lib.rs").to_string(),
            "memory:///src/lib.rs"
        );
    }

    #[test]
    fn names_and_parents() {
        let path = VfsPath::new_memory("/src/foo.tar.gz");
        assert_eq!(path.name(), "foo.tar.gz");
        assert_eq!(path.extension(), Some("gz"));
        assert_eq!(path.name_without_extension(), "foo.tar");
        assert_eq!(
            VfsPath::new_memory("/.gitignore").extension(),
            Some("gitignore")
        );
        assert_eq!(VfsPath::new_memory("/Makefile").extension(), None);
        assert_eq!(path.parent(), Some(VfsPath::new_memory("/src")));
        assert_eq!(
            VfsPath::new_memory("/src").parent(),
            Some(VfsPath::new_memory("/"))
        );
        assert_eq!(VfsPath::new_memory("/").parent(), None);
        assert_eq!(VfsPath::new_memory("/").name(), "");
        assert_eq!(VfsPath::new_local("/").parent(), None);
        assert_eq!(
            VfsPath::new_local("/a/b").parent(),
            Some(VfsPath::new_local("/a"))
        );
    }

    #[test]
    fn joins_and_relativizes() {
        let src = VfsPath::new_memory("/src");
        assert_eq!(
            src.join("../tests/a.rs"),
            VfsPath::new_memory("/tests/a.rs")
        );
        assert_eq!(src.join("/abs.rs"), VfsPath::new_memory("/abs.rs"));
        assert!(VfsPath::new_memory("/src/a.rs").starts_with(&src));
        assert!(!VfsPath::new_memory("/srcx/a.rs").starts_with(&src));
        assert!(!VfsPath::new_macro("/src/a.rs").starts_with(&src));
        assert_eq!(
            VfsPath::new_memory("/src/a/b.rs")
                .relative_to(&src)
                .as_deref(),
            Some("a/b.rs")
        );
        assert_eq!(
            VfsPath::new_memory("/a.rs")
                .relative_to(&VfsPath::new_memory("/"))
                .as_deref(),
            Some("a.rs")
        );
        let local = VfsPath::new_local("/p/src/x/y.rs");
        assert_eq!(
            local.relative_to(&VfsPath::new_local("/p")).as_deref(),
            Some("src/x/y.rs")
        );
    }
}
