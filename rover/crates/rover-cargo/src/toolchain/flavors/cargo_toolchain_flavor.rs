//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/flavors/CargoToolchainFlavor.kt

use std::env;

use camino::Utf8PathBuf;

use crate::util::expand_user_home;

use super::{RsToolchainFlavor, existing_directories};

/// Toolchains installed by rustup into `$CARGO_HOME/bin` or `~/.cargo/bin`.
#[derive(Debug, Default)]
pub struct CargoToolchainFlavor;

impl CargoToolchainFlavor {
    fn home_path_candidates(cargo_home: Option<&str>, user_home: &str) -> Vec<Utf8PathBuf> {
        let candidates = cargo_home
            .filter(|it| !it.is_empty())
            .into_iter()
            .chain([user_home])
            .map(|it| Utf8PathBuf::from(it).join("bin"));
        existing_directories(candidates)
    }
}

impl RsToolchainFlavor for CargoToolchainFlavor {
    fn get_home_path_candidates(&self) -> Vec<Utf8PathBuf> {
        let cargo_home = env::var("CARGO_HOME").ok();
        let user_home = expand_user_home("~/.cargo/");
        CargoToolchainFlavor::home_path_candidates(cargo_home.as_deref(), &user_home)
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
        let cargo_home = dir.join("cargo-home");
        let user_home = dir.join(".cargo");
        std::fs::create_dir_all(cargo_home.join("bin")).unwrap();
        std::fs::create_dir_all(user_home.join("bin")).unwrap();

        assert_eq!(
            CargoToolchainFlavor::home_path_candidates(
                Some(cargo_home.as_str()),
                user_home.as_str()
            ),
            [cargo_home.join("bin"), user_home.join("bin")]
        );
        assert_eq!(
            CargoToolchainFlavor::home_path_candidates(None, user_home.as_str()),
            [user_home.join("bin")]
        );
        assert!(
            CargoToolchainFlavor::home_path_candidates(None, dir.join("missing").as_str())
                .is_empty()
        );
    }
}
