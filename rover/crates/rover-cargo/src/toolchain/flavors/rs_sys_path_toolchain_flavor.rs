//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/flavors/RsSysPathToolchainFlavor.kt

use std::env;
use std::ffi::OsStr;

use camino::Utf8PathBuf;

use super::{RsToolchainFlavor, existing_directories};

/// Toolchains found in the directories of `PATH`.
#[derive(Debug, Default)]
pub struct RsSysPathToolchainFlavor;

impl RsSysPathToolchainFlavor {
    fn home_path_candidates(path: &OsStr) -> Vec<Utf8PathBuf> {
        let candidates = env::split_paths(path)
            .filter(|it| !it.as_os_str().is_empty())
            .filter_map(|it| Utf8PathBuf::from_path_buf(it).ok());
        existing_directories(candidates)
    }
}

impl RsToolchainFlavor for RsSysPathToolchainFlavor {
    fn get_home_path_candidates(&self) -> Vec<Utf8PathBuf> {
        let path = env::var_os("PATH").unwrap_or_default();
        RsSysPathToolchainFlavor::home_path_candidates(&path)
    }
}

#[cfg(test)]
mod tests {
    use camino::Utf8Path;

    use super::*;

    #[test]
    fn candidates() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap();
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let path = env::join_paths([dir.join("a"), dir.join("missing"), dir.join("b")]).unwrap();
        assert_eq!(
            RsSysPathToolchainFlavor::home_path_candidates(&path),
            [dir.join("a"), dir.join("b")]
        );
        assert!(RsSysPathToolchainFlavor::home_path_candidates(OsStr::new("")).is_empty());
    }
}
