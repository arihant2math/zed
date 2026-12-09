//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/flavors/RsWinToolchainFlavor.kt

use std::env;

use camino::{Utf8Path, Utf8PathBuf};

use super::{RsToolchainFlavor, existing_directories};

/// Toolchains installed by the MSI installers into `%ProgramFiles%\Rust*\bin`.
#[derive(Debug, Default)]
pub struct RsWinToolchainFlavor;

impl RsWinToolchainFlavor {
    fn home_path_candidates(program_files: &Utf8Path) -> Vec<Utf8PathBuf> {
        let Ok(entries) = program_files.read_dir_utf8() else {
            return Vec::new();
        };
        let mut candidates: Vec<Utf8PathBuf> = entries
            .filter_map(Result::ok)
            .map(|it| it.into_path())
            .filter(|it| it.is_dir())
            .filter(|it| {
                it.file_stem()
                    .is_some_and(|name| name.to_lowercase().starts_with("rust"))
            })
            .map(|it| it.join("bin"))
            .collect();
        candidates.sort();
        existing_directories(candidates)
    }
}

impl RsToolchainFlavor for RsWinToolchainFlavor {
    fn get_home_path_candidates(&self) -> Vec<Utf8PathBuf> {
        let Some(program_files) = env::var("ProgramFiles").ok() else {
            return Vec::new();
        };
        RsWinToolchainFlavor::home_path_candidates(Utf8Path::new(&program_files))
    }

    fn is_applicable(&self) -> bool {
        cfg!(windows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap();
        for name in [
            "Rust stable MSVC 1.70",
            "RustNightly.x64",
            "Other",
            "rust-no-bin",
        ] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        std::fs::create_dir_all(dir.join("Rust stable MSVC 1.70/bin")).unwrap();
        std::fs::create_dir_all(dir.join("RustNightly.x64/bin")).unwrap();
        std::fs::create_dir_all(dir.join("Other/bin")).unwrap();
        std::fs::write(dir.join("rust.txt"), "").unwrap();

        assert_eq!(
            RsWinToolchainFlavor::home_path_candidates(dir),
            [
                dir.join("Rust stable MSVC 1.70/bin"),
                dir.join("RustNightly.x64/bin")
            ]
        );
        assert!(RsWinToolchainFlavor::home_path_candidates(&dir.join("missing")).is_empty());
    }
}
