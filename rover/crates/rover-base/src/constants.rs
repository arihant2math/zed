//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/RsConstants.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/RsFileType.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/RsLanguage.kt

use crate::bundle::RsBundle;
use crate::icons::{RsIcon, RsIcons};
use crate::vfs::VfsPath;

pub const MOD_RS_FILE: &str = "mod.rs";
pub const MAIN_RS_FILE: &str = "main.rs";
pub const LIB_RS_FILE: &str = "lib.rs";
pub const ERROR_INDEX_URL: &str = "https://doc.rust-lang.org/error-index.html";

/// Rust files larger than this are treated as plain text, without parsing or indexing.
pub const RUST_FILE_SIZE_LIMIT_FOR_INTELLISENSE: u64 = 8 * 1024 * 1024;

pub struct RsConstants;

impl RsConstants {
    pub const MOD_RS_FILE: &str = MOD_RS_FILE;
    pub const MAIN_RS_FILE: &str = MAIN_RS_FILE;
    pub const LIB_RS_FILE: &str = LIB_RS_FILE;
    pub const ERROR_INDEX_URL: &str = ERROR_INDEX_URL;
}

pub struct RsFileType;

impl RsFileType {
    pub const NAME: &str = "Rust";
    pub const DEFAULT_EXTENSION: &str = "rs";
    pub const CHARSET: &str = "UTF-8";
    pub const ICON: RsIcon = RsIcons::RUST_FILE;

    pub fn description() -> String {
        RsBundle::message("label.rust.files", &[])
    }
}

pub struct RsLanguage;

impl RsLanguage {
    pub const ID: &str = "Rust";
    pub const DISPLAY_NAME: &str = "Rust";
    pub const MIME_TYPES: &[&str] = &["text/rust", "text/x-rust", "application/x-rust"];
    pub const IS_CASE_SENSITIVE: bool = true;
}

/// Whether `path` has the Rust file type, i.e. the `.rs` extension.
pub fn is_rust_file(path: &VfsPath) -> bool {
    path.extension() == Some(RsFileType::DEFAULT_EXTENSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_files() {
        assert!(is_rust_file(&VfsPath::new_memory("/src/main.rs")));
        assert!(is_rust_file(&VfsPath::new_macro("/a/b/expansion.rs")));
        assert!(!is_rust_file(&VfsPath::new_memory("/Cargo.toml")));
        assert!(!is_rust_file(&VfsPath::new_memory("/src/rs")));
        assert_eq!(RsFileType::description(), "Rust files");
    }
}
