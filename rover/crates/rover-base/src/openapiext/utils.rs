//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/utils.kt

use std::env;
use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};

use camino::Utf8PathBuf;

use crate::experiments::{Experiments, FeatureOverrideGuard};
use crate::user_data::{Key, UserDataMap};
use crate::vfs::{VfsPath, VirtualFile};

pub const PLUGIN_ID: &str = "org.rust.lang";

static UNIT_TEST_MODE: AtomicBool = AtomicBool::new(false);

/// Whether the engine runs under the test harness, which enables test-only assertions.
pub fn is_unit_test_mode() -> bool {
    UNIT_TEST_MODE.load(Ordering::Relaxed)
}

pub fn set_unit_test_mode(enabled: bool) {
    UNIT_TEST_MODE.store(enabled, Ordering::Relaxed);
}

/// Rover never shows UI itself; clients render everything.
pub fn is_headless_environment() -> bool {
    true
}

pub fn test_assert(action: impl FnOnce() -> bool) {
    test_assert_with_lazy_message(action, || "Assertion failed");
}

/// Panics with the message if `action` fails in unit test mode; `action` is not evaluated
/// otherwise.
pub fn test_assert_with_lazy_message<M: Display>(
    action: impl FnOnce() -> bool,
    lazy_message: impl FnOnce() -> M,
) {
    if is_unit_test_mode() && !action() {
        panic!("{}", lazy_message());
    }
}

pub fn is_feature_enabled(feature_id: &str) -> bool {
    // Allows configuring experimental features of headless runs from the environment.
    if is_headless_environment() {
        match env::var(feature_id).as_deref() {
            Ok("true") => return true,
            Ok("false") => return false,
            _ => {}
        }
    }
    Experiments::is_feature_enabled(feature_id)
}

pub fn set_feature_enabled(feature_id: &str, enabled: bool) {
    Experiments::set_feature_enabled(feature_id, enabled);
}

/// Runs `action` with the features enabled on the current thread.
pub fn run_with_enabled_features<T>(feature_ids: &[&str], action: impl FnOnce() -> T) -> T {
    let _guards: Vec<FeatureOverrideGuard> = feature_ids
        .iter()
        .map(|feature_id| Experiments::override_on_thread(feature_id, true))
        .collect();
    action()
}

/// Returns the value cached in `data_holder` under `key` if it was computed for an equal
/// `dependency`, and computes and caches it otherwise.
pub fn get_cached_or_compute<T, D>(
    data_holder: &UserDataMap,
    key: &Key<(T, D)>,
    dependency: D,
    provider: impl FnOnce() -> T,
) -> T
where
    T: Clone + Send + Sync + 'static,
    D: PartialEq + Send + Sync + 'static,
{
    if let Some(cached) = data_holder.get(key)
        && cached.1 == dependency
    {
        return cached.0.clone();
    }
    let value = provider();
    data_holder.put(key, (value.clone(), dependency));
    value
}

pub trait UtilsVirtualFileExt<'a> {
    /// Resolves `path` against this file, or within the same file system if it is absolute.
    fn find_file_by_maybe_relative_path(&self, path: &str) -> Option<VirtualFile<'a>>;

    /// Follows the `/`-separated `path` as far as it exists, returning the last existing file
    /// and the segments that could not be resolved.
    fn find_nearest_existing_file(&self, path: &str) -> (VirtualFile<'a>, Vec<String>);

    fn path_as_path(&self) -> Option<Utf8PathBuf>;
}

impl<'a> UtilsVirtualFileExt<'a> for VirtualFile<'a> {
    fn find_file_by_maybe_relative_path(&self, path: &str) -> Option<VirtualFile<'a>> {
        self.vfs().find_file(&self.path().join(path))
    }

    fn find_nearest_existing_file(&self, path: &str) -> (VirtualFile<'a>, Vec<String>) {
        let segments: Vec<&str> = path.split('/').filter(|it| !it.is_empty()).collect();
        let mut file = *self;
        for (index, segment) in segments.iter().enumerate() {
            match file.find_child(segment) {
                Some(child) => file = child,
                None => {
                    return (
                        file,
                        segments[index..].iter().map(|it| it.to_string()).collect(),
                    );
                }
            }
        }
        (file, Vec::new())
    }

    fn path_as_path(&self) -> Option<Utf8PathBuf> {
        match self.path() {
            VfsPath::Local(path) => Some(path),
            VfsPath::Memory(path) => Some(Utf8PathBuf::from(path)),
            VfsPath::Macro(_) => None,
        }
    }
}

/// Re-reads a directory and everything below it from disk.
pub fn fully_refresh_directory(directory: &VirtualFile<'_>) {
    directory.vfs().refresh(&directory.path());
}

pub trait UtilsStringExt {
    /// Escapes the XML entities `<`, `>`, `&`, `'` and `"`.
    fn escaped(&self) -> String;
}

impl UtilsStringExt for str {
    fn escaped(&self) -> String {
        let mut result = String::with_capacity(self.len());
        for c in self.chars() {
            match c {
                '<' => result.push_str("&lt;"),
                '>' => result.push_str("&gt;"),
                '&' => result.push_str("&amp;"),
                '\'' => result.push_str("&#39;"),
                '"' => result.push_str("&quot;"),
                c => result.push(c),
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiments::RsExperiments;
    use crate::vfs::{Vfs, VfsPath};

    #[test]
    fn escapes_xml() {
        assert_eq!(
            "<a href='x'>&\"</a>".escaped(),
            "&lt;a href=&#39;x&#39;&gt;&amp;&quot;&lt;/a&gt;"
        );
    }

    #[test]
    fn test_assertions() {
        test_assert(|| true);
        set_unit_test_mode(true);
        let result =
            std::panic::catch_unwind(|| test_assert_with_lazy_message(|| false, || "broken"));
        assert!(result.is_err());
    }

    #[test]
    fn enabled_features() {
        let feature = RsExperiments::SOURCE_BASED_COVERAGE;
        assert!(!is_feature_enabled(feature));
        assert!(run_with_enabled_features(
            &[feature],
            || is_feature_enabled(feature)
        ));
        assert!(!is_feature_enabled(feature));
    }

    #[test]
    fn cached_or_compute() {
        static KEY: Key<(String, u32)> = Key::new("cached");
        let holder = UserDataMap::new();
        assert_eq!(
            get_cached_or_compute(&holder, &KEY, 1, || "a".to_owned()),
            "a"
        );
        assert_eq!(
            get_cached_or_compute(&holder, &KEY, 1, || "b".to_owned()),
            "a"
        );
        assert_eq!(
            get_cached_or_compute(&holder, &KEY, 2, || "c".to_owned()),
            "c"
        );
    }

    #[test]
    fn virtual_file_lookups() {
        let vfs = Vfs::new();
        let main = vfs
            .write_file(&VfsPath::new_memory("/src/main.rs"), "")
            .unwrap();
        let root = vfs.find_file(&VfsPath::new_memory("/")).unwrap();
        let src = root.find_child("src").unwrap();

        assert_eq!(
            src.find_file_by_maybe_relative_path("main.rs")
                .map(|it| it.file_id()),
            Some(main)
        );
        assert_eq!(
            src.find_file_by_maybe_relative_path("/src/main.rs")
                .map(|it| it.file_id()),
            Some(main)
        );

        let (nearest, rest) = root.find_nearest_existing_file("src/foo/bar.rs");
        assert_eq!(nearest, src);
        assert_eq!(rest, ["foo", "bar.rs"]);
        let (nearest, rest) = root.find_nearest_existing_file("src/main.rs");
        assert_eq!(nearest.file_id(), main);
        assert!(rest.is_empty());
        assert_eq!(src.path_as_path(), Some(Utf8PathBuf::from("/src")));
    }
}
