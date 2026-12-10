use std::env;

use camino::{Utf8Path, Utf8PathBuf};

use crate::util::expand_user_home;

use super::{RsToolchainFlavor, existing_directories};

/// Ferrocene toolchains installed by `criticalup`: its proxies in `<root>/bin`, which pick the
/// toolchain of the project's `criticalup.toml`, and the installed toolchains in
/// `<root>/toolchains/<installation>/bin`.
#[derive(Debug, Default)]
pub struct CriticalupToolchainFlavor;

impl CriticalupToolchainFlavor {
    pub const ROOT_ENV: &str = "CRITICALUP_ROOT";

    /// The installation root of criticalup: `CRITICALUP_ROOT` or `criticalup` in the user data
    /// directory of the platform.
    pub fn root() -> Option<Utf8PathBuf> {
        if let Some(root) = env::var(CriticalupToolchainFlavor::ROOT_ENV)
            .ok()
            .filter(|it| !it.is_empty())
        {
            return Some(Utf8PathBuf::from(root));
        }
        let data_dir = if cfg!(windows) {
            Utf8PathBuf::from(env::var("APPDATA").ok().filter(|it| !it.is_empty())?)
        } else if cfg!(target_os = "macos") {
            Utf8PathBuf::from(expand_user_home("~/Library/Application Support"))
        } else {
            match env::var("XDG_DATA_HOME").ok().filter(|it| !it.is_empty()) {
                Some(dir) => Utf8PathBuf::from(dir),
                None => Utf8PathBuf::from(expand_user_home("~/.local/share")),
            }
        };
        Some(data_dir.join("criticalup"))
    }

    fn home_path_candidates(root: &Utf8Path) -> Vec<Utf8PathBuf> {
        let mut toolchains: Vec<Utf8PathBuf> = root
            .join("toolchains")
            .read_dir_utf8()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|it| it.into_path().join("bin"))
            .collect();
        toolchains.sort();
        existing_directories([root.join("bin")].into_iter().chain(toolchains))
    }
}

impl RsToolchainFlavor for CriticalupToolchainFlavor {
    fn get_home_path_candidates(&self) -> Vec<Utf8PathBuf> {
        CriticalupToolchainFlavor::root()
            .map(|root| CriticalupToolchainFlavor::home_path_candidates(&root))
            .unwrap_or_default()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use super::*;
    use crate::cargo::CargoConfig;
    use crate::project::workspace::StandardLibrary;
    use crate::toolchain::flavors::get_flavor;
    use crate::toolchain::flavors::tests::create_tools;
    use crate::toolchain::rs_local_toolchain::tests::{CARGO, FakeToolchain};
    use crate::toolchain::tools::{RustcExt, RustupExt};
    use crate::util::DownloadResult;

    const FERROCENE_RUSTC: &str = r#"#!/bin/sh
case "$*" in
"--version --verbose")
    printf 'rustc 1.83.0 (90b35a623 2024-11-26) (Ferrocene by Ferrous Systems)\nbinary: rustc\ncommit-hash: 90b35a6239c3d8bdabc530a6a0816f7ff89a0aaf\ncommit-date: 2024-11-26\nhost: x86_64-unknown-linux-gnu\nrelease: 1.83.0\nLLVM version: 19.1.1\n' ;;
"--print sysroot")
    echo "$(dirname "$0")/sysroot" ;;
*)
    exit 1 ;;
esac
"#;

    /// `rustup` with the Ferrocene toolchain linked by `criticalup link create`: custom
    /// toolchains have no components.
    const LINKED_RUSTUP: &str = r#"#!/bin/sh
case "$*" in
"show active-toolchain")
    echo "ferrocene active because: overridden by '$PWD/rust-toolchain.toml'" ;;
"component list"|"target list")
    echo "error: toolchain 'ferrocene' does not support components" >&2
    exit 1 ;;
*)
    exit 1 ;;
esac
"#;

    fn add_stdlib_sources(fake: &FakeToolchain) {
        let library = fake.bin().join("sysroot/lib/rustlib/src/rust/library");
        for name in ["core", "alloc", "std"] {
            let src = library.join(name).join("src");
            fs::create_dir_all(&src).unwrap();
            fs::write(src.join("lib.rs"), "").unwrap();
            fs::write(
                library.join(name).join("Cargo.toml"),
                format!("[package]\nname = \"{name}\"\nedition = \"2021\"\n"),
            )
            .unwrap();
        }
    }

    fn check_stdlib(fake: &FakeToolchain, sources: &Utf8Path) {
        let version = fake
            .toolchain
            .rustc()
            .query_version(Some(fake.path()))
            .unwrap();
        assert_eq!(version.semver, semver::Version::new(1, 83, 0));
        let stdlib = StandardLibrary::from_path(
            None,
            sources,
            Some(&version),
            None,
            &CargoConfig::default(),
            false,
        )
        .unwrap();
        let names: Vec<&str> = stdlib.crates().iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["core", "std", "alloc"]);
    }

    #[test]
    fn ferrocene_toolchain_installed_by_criticalup() {
        let fake = FakeToolchain::with_tools(&[("rustc", FERROCENE_RUSTC), ("cargo", CARGO)]);
        add_stdlib_sources(&fake);
        assert!(get_flavor(&fake.bin()).is_some());
        assert!(!fake.toolchain.is_rustup_available());
        let sources = fake
            .toolchain
            .rustc()
            .get_stdlib_from_sysroot(fake.path())
            .unwrap();
        check_stdlib(&fake, &sources);
    }

    #[test]
    fn ferrocene_toolchain_linked_to_rustup() {
        let fake = FakeToolchain::with_tools(&[
            ("rustc", FERROCENE_RUSTC),
            ("cargo", CARGO),
            ("rustup", LINKED_RUSTUP),
        ]);
        add_stdlib_sources(&fake);
        let rustup = fake.toolchain.rustup(fake.path()).unwrap();
        assert_eq!(rustup.active_toolchain_name().as_deref(), Some("ferrocene"));
        let DownloadResult::Ok(sources) = rustup.download_stdlib(None, None) else {
            panic!("the stdlib of a linked toolchain must be found in its sysroot");
        };
        assert_eq!(sources, fake.bin().join("sysroot/lib/rustlib/src/rust"));
        check_stdlib(&fake, &sources);
    }

    #[test]
    fn candidates() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        create_tools(&root.join("bin"), &["cargo", "rustc", "criticalup"]);
        create_tools(&root.join("toolchains/b2c4/bin"), &["cargo", "rustc"]);
        create_tools(&root.join("toolchains/a1f0/bin"), &["rustc"]);
        std::fs::create_dir_all(root.join("toolchains/empty")).unwrap();

        assert_eq!(
            CriticalupToolchainFlavor::home_path_candidates(root),
            [
                root.join("bin"),
                root.join("toolchains/a1f0/bin"),
                root.join("toolchains/b2c4/bin"),
            ]
        );
        let valid: Vec<_> = CriticalupToolchainFlavor::home_path_candidates(root)
            .into_iter()
            .filter(|it| CriticalupToolchainFlavor.is_valid_toolchain_path(it))
            .collect();
        assert_eq!(valid, [root.join("bin"), root.join("toolchains/b2c4/bin")]);
        assert!(CriticalupToolchainFlavor::home_path_candidates(&root.join("missing")).is_empty());
    }
}
