//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/flavors/RsToolchainFlavor.kt

use camino::{Utf8Path, Utf8PathBuf};

use crate::toolchain::tools::{Cargo, Rustc};
use crate::util::ToolchainUtilPathExt;

use super::{
    CargoToolchainFlavor, CriticalupToolchainFlavor, RsMacToolchainFlavor,
    RsSysPathToolchainFlavor, RsUnixToolchainFlavor, RsWinToolchainFlavor,
};

/// A kind of toolchain installation, knowing where such toolchains are usually located.
pub trait RsToolchainFlavor: Send + Sync {
    fn suggest_home_paths(&self) -> Vec<Utf8PathBuf> {
        self.get_home_path_candidates()
            .into_iter()
            .filter(|it| self.is_valid_toolchain_path(it))
            .collect()
    }

    fn get_home_path_candidates(&self) -> Vec<Utf8PathBuf>;

    /// The flavor is returned by [`get_applicable_flavors`] only if this returns true.
    fn is_applicable(&self) -> bool {
        true
    }

    /// Whether `path` is the home of a Rust toolchain of this flavor.
    fn is_valid_toolchain_path(&self, path: &Utf8Path) -> bool {
        path.is_dir()
            && self.has_executable(path, Rustc::NAME)
            && self.has_executable(path, Cargo::NAME)
    }

    fn has_executable(&self, path: &Utf8Path, tool_name: &str) -> bool {
        path.has_executable(tool_name)
    }

    fn path_to_executable(&self, path: &Utf8Path, tool_name: &str) -> Utf8PathBuf {
        path.path_to_executable(tool_name)
    }
}

/// All registered flavors, in the order they are queried.
pub(crate) fn toolchain_flavors() -> &'static [&'static dyn RsToolchainFlavor] {
    &[
        &CargoToolchainFlavor,
        &RsSysPathToolchainFlavor,
        &RsUnixToolchainFlavor,
        &RsMacToolchainFlavor,
        &RsWinToolchainFlavor,
        &CriticalupToolchainFlavor,
    ]
}

pub fn get_applicable_flavors() -> Vec<&'static dyn RsToolchainFlavor> {
    toolchain_flavors()
        .iter()
        .copied()
        .filter(|it| it.is_applicable())
        .collect()
}

pub fn get_flavor(path: &Utf8Path) -> Option<&'static dyn RsToolchainFlavor> {
    get_applicable_flavors()
        .into_iter()
        .find(|flavor| flavor.is_valid_toolchain_path(path))
}

/// The directories among `candidates`, in order.
pub(crate) fn existing_directories(
    candidates: impl IntoIterator<Item = Utf8PathBuf>,
) -> Vec<Utf8PathBuf> {
    candidates.into_iter().filter(|it| it.is_dir()).collect()
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// Creates executable files named `tools` in `dir`.
    pub(crate) fn create_tools(dir: &Utf8Path, tools: &[&str]) {
        fs::create_dir_all(dir).unwrap();
        for tool in tools {
            let path = dir.join(tool);
            fs::write(&path, "").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    struct FixedFlavor(Vec<Utf8PathBuf>);

    impl RsToolchainFlavor for FixedFlavor {
        fn get_home_path_candidates(&self) -> Vec<Utf8PathBuf> {
            self.0.clone()
        }
    }

    #[test]
    fn suggest_home_paths() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap();
        let valid = dir.join("valid");
        let no_rustc = dir.join("no-rustc");
        create_tools(&valid, &["cargo", "rustc"]);
        create_tools(&no_rustc, &["cargo"]);

        let flavor = FixedFlavor(vec![dir.join("missing"), no_rustc.clone(), valid.clone()]);
        assert_eq!(flavor.suggest_home_paths(), std::slice::from_ref(&valid));
        assert!(flavor.is_valid_toolchain_path(&valid));
        assert!(!flavor.is_valid_toolchain_path(&no_rustc));
        assert!(!flavor.is_valid_toolchain_path(&valid.join("cargo")));
        assert_eq!(
            flavor.path_to_executable(&valid, "cargo"),
            valid.join("cargo")
        );

        assert!(get_flavor(&valid).is_some());
        assert!(get_flavor(&no_rustc).is_none());
    }

    #[test]
    fn applicable_flavors() {
        let count = get_applicable_flavors().len();
        if cfg!(target_os = "macos") {
            assert_eq!(count, 5);
        } else {
            assert_eq!(count, 4);
        }
    }
}
