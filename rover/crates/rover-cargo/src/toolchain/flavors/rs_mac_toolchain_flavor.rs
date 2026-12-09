//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/flavors/RsMacToolchainFlavor.kt

use camino::Utf8PathBuf;

use super::{RsToolchainFlavor, existing_directories};

/// Toolchains installed by Homebrew.
#[derive(Debug, Default)]
pub struct RsMacToolchainFlavor;

impl RsToolchainFlavor for RsMacToolchainFlavor {
    fn get_home_path_candidates(&self) -> Vec<Utf8PathBuf> {
        existing_directories([Utf8PathBuf::from("/usr/local/Cellar/rust/bin")])
    }

    fn is_applicable(&self) -> bool {
        cfg!(target_os = "macos")
    }
}
