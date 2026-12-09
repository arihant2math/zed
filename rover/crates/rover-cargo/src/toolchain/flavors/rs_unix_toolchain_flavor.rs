//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/flavors/RsUnixToolchainFlavor.kt

use camino::Utf8PathBuf;

use super::{RsToolchainFlavor, existing_directories};

/// Toolchains installed system-wide on Unix.
#[derive(Debug, Default)]
pub struct RsUnixToolchainFlavor;

impl RsToolchainFlavor for RsUnixToolchainFlavor {
    fn get_home_path_candidates(&self) -> Vec<Utf8PathBuf> {
        existing_directories(["/usr/local/bin", "/usr/bin"].map(Utf8PathBuf::from))
    }

    fn is_applicable(&self) -> bool {
        cfg!(unix)
    }
}
