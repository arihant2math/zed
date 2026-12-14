//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/RsLocalToolchain.kt

use std::path::Path;
use std::process::Command;

use camino::{Utf8Path, Utf8PathBuf};

use crate::util::{ToolchainUtilPathExt, expand_user_home, is_executable};

use super::RsToolchainBase;

const RUSTUP_TOOLCHAIN: &str = "RUSTUP_TOOLCHAIN";
const RUSTUP_TOOLCHAIN_SOURCE: &str = "RUSTUP_TOOLCHAIN_SOURCE";

/// A toolchain on the machine running Rover.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsLocalToolchain {
    location: Utf8PathBuf,
    /// The toolchain the rustup proxies in `location` must run, overriding the one rustup
    /// would pick for the working directory.
    rustup_toolchain: Option<String>,
}

impl RsLocalToolchain {
    pub fn new(location: impl Into<Utf8PathBuf>) -> RsLocalToolchain {
        RsLocalToolchain {
            location: location.into(),
            rustup_toolchain: None,
        }
    }

    /// The rustup proxies in `location` running the toolchain `name` in every directory.
    pub fn with_rustup_toolchain(
        location: impl Into<Utf8PathBuf>,
        name: impl Into<String>,
    ) -> RsLocalToolchain {
        RsLocalToolchain {
            location: location.into(),
            rustup_toolchain: Some(name.into()),
        }
    }

    pub fn rustup_toolchain(&self) -> Option<&str> {
        self.rustup_toolchain.as_deref()
    }
}

/// The `RUSTUP_TOOLCHAIN` the user set for this process. Rustup proxies (e.g. `cargo run`) set
/// it for their child processes too, but since rustup 1.28 they also set
/// `RUSTUP_TOOLCHAIN_SOURCE` to where the toolchain came from, which is `env` only if it was
/// already set.
pub(crate) fn explicit_rustup_toolchain() -> Option<String> {
    let toolchain = std::env::var(RUSTUP_TOOLCHAIN).ok()?;
    let source = std::env::var(RUSTUP_TOOLCHAIN_SOURCE).ok();
    is_explicit_rustup_toolchain(&toolchain, source.as_deref()).then_some(toolchain)
}

fn is_explicit_rustup_toolchain(toolchain: &str, source: Option<&str>) -> bool {
    !toolchain.is_empty() && source.is_none_or(|it| it == "env")
}

/// Whether `directory` or one of its ancestors has a `rust-toolchain` file.
fn pins_toolchain(directory: &Path) -> bool {
    directory.ancestors().any(|dir| {
        ["rust-toolchain", "rust-toolchain.toml"]
            .iter()
            .any(|file| dir.join(file).is_file())
    })
}

impl RsToolchainBase for RsLocalToolchain {
    fn location(&self) -> &Utf8Path {
        &self.location
    }

    fn file_separator(&self) -> &str {
        std::path::MAIN_SEPARATOR_STR
    }

    fn execution_timeout_in_milliseconds(&self) -> u64 {
        1000
    }

    /// A toolchain pinned by a `rust-toolchain` file of the working directory must win over the
    /// `RUSTUP_TOOLCHAIN` that a rustup proxy (e.g. `cargo run`) set for this process, but not
    /// over one the user set.
    fn patch_command_line(&self, mut command_line: Command, _with_sudo: bool) -> Command {
        let explicit = command_line
            .get_envs()
            .any(|(name, _)| name == RUSTUP_TOOLCHAIN);
        if explicit {
            return command_line;
        }
        if let Some(toolchain) = &self.rustup_toolchain {
            command_line.env(RUSTUP_TOOLCHAIN, toolchain);
        } else if explicit_rustup_toolchain().is_none()
            && command_line.get_current_dir().is_some_and(pins_toolchain)
        {
            command_line.env_remove(RUSTUP_TOOLCHAIN);
        }
        command_line
    }

    fn to_local_path(&self, remote_path: &str) -> String {
        remote_path.to_owned()
    }

    fn to_remote_path(&self, local_path: &str) -> String {
        local_path.to_owned()
    }

    fn expand_user_home(&self, remote_path: &str) -> String {
        expand_user_home(remote_path)
    }

    fn get_executable_name(&self, tool_name: &str) -> String {
        if cfg!(windows) {
            format!("{tool_name}.exe")
        } else {
            tool_name.to_owned()
        }
    }

    fn path_to_executable(&self, tool_name: &str) -> Utf8PathBuf {
        self.location.path_to_executable(tool_name)
    }

    fn has_executable(&self, exec: &str) -> bool {
        self.location.has_executable(exec)
    }

    fn has_cargo_executable(&self, exec: &str) -> bool {
        is_executable(&self.path_to_cargo_executable(exec))
    }
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;

    use parking_lot::{Mutex, MutexGuard};
    use tempfile::TempDir;

    use super::*;
    use crate::toolchain::{BacktraceMode, EnvironmentVariablesData, get_toolchain};

    /// Serializes the creation and the execution of fake tools: executing a script while
    /// another thread has a file open for writing may fail with `ETXTBSY`.
    pub(crate) static PROCESS_LOCK: Mutex<()> = Mutex::new(());

    pub(crate) const RUSTC: &str = r#"#!/bin/sh
case "$*" in
"--version --verbose")
    printf 'rustc 1.70.0 (90c541806 2023-05-31)\nbinary: rustc\ncommit-hash: 90c541806f23a127002de5b4038be731ba1458ca\ncommit-date: 2023-05-31\nhost: x86_64-unknown-linux-gnu\nrelease: 1.70.0\n' ;;
"--print sysroot")
    echo "$(dirname "$0")/sysroot" ;;
"--print cfg")
    printf 'unix\ntarget_os="linux"\n'
    if [ "$RUSTC_BOOTSTRAP" = 1 ]; then echo bootstrap; fi ;;
"--print target-list")
    printf 'x86_64-unknown-linux-gnu\nwasm32-unknown-unknown\n' ;;
"--print cfg --target thumbv7em-none-eabihf -Z unstable-options --cfg board -C target-cpu=cortex-m7")
    printf 'target_os="none"\ntarget_arch="arm"\nboard\n' ;;
*)
    exit 1 ;;
esac
"#;

    pub(crate) const RUSTUP: &str = r#"#!/bin/sh
case "$*" in
"component list")
    printf 'clippy-x86_64-unknown-linux-gnu\nrust-src (installed)\nrustfmt-x86_64-unknown-linux-gnu (installed)\n' ;;
"target list")
    printf 'wasm32-unknown-unknown\nx86_64-unknown-linux-gnu (installed)\n' ;;
"show active-toolchain")
    if [ "$RUSTUP_AUTO_INSTALL" != 0 ]; then sleep 5; fi
    echo "stable-x86_64-unknown-linux-gnu active because: it's the default toolchain" ;;
"component add "*)
    echo "error: component $3 is unavailable" >&2
    exit 1 ;;
"target add "*)
    exit 0 ;;
*)
    exit 1 ;;
esac
"#;

    pub(crate) const CARGO: &str = r#"#!/bin/sh
case "$*" in
"install --list")
    printf 'cargo-generate v0.8.0:\n    cargo-generate\ncargo-expand v1.0.16:\n    cargo-expand\n' ;;
"help check")
    echo '      --all-targets         Check all targets' ;;
"metadata "*)
    echo 'warning: some noise'
    printf '{"packages":[],"resolve":{"nodes":[]},"version":1,"workspace_members":[],"workspace_root":"%s","extra":1}\n' "$PWD" ;;
*"check --message-format json --workspace --all-targets"*)
    echo "$RUSTC_BOOTSTRAP $*" >> check-args
    if grep -qs build-std .cargo/config.toml && ! echo "$*" | grep -q -- --target; then
        echo 'error: -Zbuild-std requires --target' >&2
        exit 101
    fi
    if [ -f build.rs ]; then
        echo '{"reason":"compiler-message","package_id":"foo 0.1.0","target":{"kind":["custom-build"],"name":"build-script-build"},"message":{"level":"warning","rendered":"warning: unused"}}'
        printf 'error: failed to run custom build command for `foo v0.1.0 (%s)`\n\nCaused by:\n  process did not exit successfully (exit status: 1)\n  --- stderr\n  libfoo not found\nwarning: build failed, waiting for other jobs to finish...\n' "$PWD" >&2
        exit 101
    fi
    echo '{"reason":"build-finished","success":true}' ;;
"rustc -Z unstable-options --print cfg")
    printf 'unix\nfeature="foo"\n' ;;
"-Z unstable-options config get")
    printf 'build.target = "wasm32-unknown-unknown"\nenv.FOO = "bar"\n' ;;
*)
    echo "$*"
    exit 101 ;;
esac
"#;

    /// A toolchain of shell scripts imitating `rustc`, `cargo` and `rustup`.
    pub(crate) struct FakeToolchain {
        pub(crate) dir: TempDir,
        pub(crate) toolchain: Arc<dyn RsToolchainBase>,
        _guard: MutexGuard<'static, ()>,
    }

    impl FakeToolchain {
        pub(crate) fn new() -> FakeToolchain {
            FakeToolchain::with_tools(&[("rustc", RUSTC), ("rustup", RUSTUP), ("cargo", CARGO)])
        }

        /// A toolchain of the given `(name, script)` tools, e.g. [`RUSTC`] with another `rustup`.
        pub(crate) fn with_tools(tools: &[(&str, &str)]) -> FakeToolchain {
            let guard = PROCESS_LOCK.lock();
            let dir = tempfile::tempdir().unwrap();
            let bin = Utf8Path::from_path(dir.path()).unwrap().join("bin");
            fs::create_dir_all(&bin).unwrap();
            for &(name, script) in tools {
                let path = bin.join(name);
                fs::write(&path, script).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            fs::create_dir_all(bin.join("sysroot/lib/rustlib/src/rust/library")).unwrap();
            FakeToolchain {
                dir,
                toolchain: get_toolchain(&bin).unwrap(),
                _guard: guard,
            }
        }

        pub(crate) fn path(&self) -> &Utf8Path {
            Utf8Path::from_path(self.dir.path()).unwrap()
        }

        pub(crate) fn bin(&self) -> Utf8PathBuf {
            self.path().join("bin")
        }
    }

    #[test]
    fn toolchain_paths() {
        let fake = FakeToolchain::new();
        let toolchain = &fake.toolchain;
        let bin = fake.bin();
        assert!(toolchain.looks_like_valid_toolchain());
        assert_eq!(toolchain.presentable_location(), bin.join("cargo"));
        assert_eq!(toolchain.path_to_executable("rustc"), bin.join("rustc"));
        assert!(toolchain.has_executable("rustup"));
        assert!(!toolchain.has_executable("xargo"));
        assert!(toolchain.has_cargo_executable("cargo"));
        assert_eq!(
            toolchain.path_to_cargo_executable("cargo"),
            bin.join("cargo")
        );
        assert_eq!(
            toolchain.path_to_cargo_executable("rover-missing-tool"),
            Utf8PathBuf::from(expand_user_home("~/.cargo/bin")).join("rover-missing-tool")
        );
        assert!(!RsLocalToolchain::new(fake.path()).looks_like_valid_toolchain());
    }

    #[test]
    fn rustup_toolchain_set_by_the_user_or_by_a_proxy() {
        assert!(is_explicit_rustup_toolchain("1.81.0", None));
        assert!(is_explicit_rustup_toolchain("1.81.0", Some("env")));
        assert!(!is_explicit_rustup_toolchain("stable", Some("default")));
        assert!(!is_explicit_rustup_toolchain(
            "1.100.0",
            Some("toolchain-file")
        ));
        assert!(!is_explicit_rustup_toolchain("", None));
    }

    #[test]
    fn rustup_toolchain_override() {
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("rust-toolchain"), "1.81.0\n").unwrap();
        let rustup_toolchain = |toolchain: &RsLocalToolchain, command: Command| {
            toolchain
                .patch_command_line(command, false)
                .get_envs()
                .find(|(name, _)| *name == RUSTUP_TOOLCHAIN)
                .and_then(|(_, value)| value.map(|it| it.to_str().unwrap().to_owned()))
        };
        let mut command = Command::new("cargo");
        command.current_dir(project.path());
        let toolchain = RsLocalToolchain::with_rustup_toolchain("/home/u/.cargo/bin", "stable");
        assert_eq!(toolchain.rustup_toolchain(), Some("stable"));
        assert_eq!(
            rustup_toolchain(&toolchain, command).as_deref(),
            Some("stable")
        );
        let mut command = Command::new("cargo");
        command
            .current_dir(project.path())
            .env(RUSTUP_TOOLCHAIN, "nightly");
        assert_eq!(
            rustup_toolchain(&toolchain, command).as_deref(),
            Some("nightly")
        );
    }

    #[test]
    fn general_command_line() {
        let fake = FakeToolchain::new();
        let input = fake.path().join("input.txt");
        fs::write(&input, "").unwrap();
        let envs = EnvironmentVariablesData::create(
            [("RUST_BACKTRACE".to_owned(), "0".to_owned())]
                .into_iter()
                .collect(),
            false,
        );
        let command = fake.toolchain.create_general_command_line(
            &fake.bin().join("cargo"),
            fake.path(),
            Some(&input),
            BacktraceMode::Full,
            &envs,
            &["build".to_owned()],
            false,
            true,
        );
        let envs: Vec<_> = command
            .get_envs()
            .map(|(key, value)| (key.to_str().unwrap(), value.unwrap().to_str().unwrap()))
            .collect();
        assert!(envs.contains(&("TERM", "ansi")));
        assert!(envs.contains(&("RUST_BACKTRACE", "0")));
        assert!(!envs.contains(&("RUST_BACKTRACE", "full")));
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [std::ffi::OsStr::new("build")]
        );
    }
}
