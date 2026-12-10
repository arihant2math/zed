//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/RsPathManager.kt

use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const PLUGIN_DIR_NAME: &str = "rover";

/// Locations of Rover's bundled helpers and of its caches.
pub struct RsPathManager;

impl RsPathManager {
    pub const INTELLIJ_RUST_NATIVE_HELPER: &str = "intellij-rust-native-helper";

    pub fn pretty_printers_dir() -> Option<PathBuf> {
        Some(RsPathManager::plugin_dir()?.join("prettyPrinters"))
    }

    /// The directory of the running executable, next to which bundled helpers are installed.
    fn plugin_dir() -> Option<PathBuf> {
        let executable = env::current_exe()
            .inspect_err(|error| tracing::warn!("Failed to locate the current executable: {error}"))
            .ok()?;
        executable.parent().map(Path::to_path_buf)
    }

    pub fn native_helper(is_wsl_toolchain: bool) -> Option<PathBuf> {
        let helper = RsPathManager::INTELLIJ_RUST_NATIVE_HELPER;
        let (os, binary_name) = if cfg!(target_os = "linux") || is_wsl_toolchain {
            ("linux", helper.to_owned())
        } else if cfg!(target_os = "macos") {
            ("macos", helper.to_owned())
        } else if cfg!(target_os = "windows") {
            ("windows", format!("{helper}.exe"))
        } else {
            return None;
        };
        let arch = match env::consts::ARCH {
            "x86_64" => "x86-64",
            "aarch64" => "arm64",
            _ => return None,
        };
        let native_helper_path = RsPathManager::plugin_dir()?
            .join("bin")
            .join(os)
            .join(arch)
            .join(binary_name);
        if !native_helper_path.exists() {
            return None;
        }
        make_executable(&native_helper_path).then_some(native_helper_path)
    }

    /// The `RUSTC_WRAPPER` of the build script evaluation: the native helper, or a script with
    /// the same behavior where the helper is not installed.
    pub fn build_script_wrapper(is_wsl_toolchain: bool) -> Option<PathBuf> {
        RsPathManager::native_helper(is_wsl_toolchain).or_else(|| {
            if is_wsl_toolchain {
                return None;
            }
            static SCRIPT: OnceLock<Option<PathBuf>> = OnceLock::new();
            SCRIPT.get_or_init(install_rustc_wrapper_script).clone()
        })
    }

    pub fn plugin_dir_in_system() -> Option<PathBuf> {
        Some(system_path()?.join(PLUGIN_DIR_NAME))
    }

    pub fn stdlib_dependencies_dir() -> Option<PathBuf> {
        Some(RsPathManager::plugin_dir_in_system()?.join("stdlib"))
    }

    pub fn temp_plugin_dir_in_system() -> PathBuf {
        env::temp_dir().join(PLUGIN_DIR_NAME)
    }
}

/// The per-user cache directory of the platform.
fn system_path() -> Option<PathBuf> {
    let non_empty = |name: &str| {
        env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "windows") {
        non_empty("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        Some(non_empty("HOME")?.join("Library/Caches"))
    } else {
        non_empty("XDG_CACHE_HOME").or_else(|| Some(non_empty("HOME")?.join(".cache")))
    }
}

/// Skips the compilation of `cargo check` and runs any other `rustc` call, like the rustc wrapper
/// of the native helper. Calls of build scripts are not skipped, and `RUSTC_BOOTSTRAP`, which is
/// only meant for `cargo`, is restored to the original value.
#[cfg(unix)]
const RUSTC_WRAPPER_SCRIPT: &str = r#"#!/bin/sh
rustc=$1
shift
if [ -z "${CARGO_CFG_TARGET_ARCH+x}" ]; then
    for arg in "$@"; do
        case $arg in
            --emit=*metadata*)
                case $arg in
                    *link*) ;;
                    *) exit 0 ;;
                esac
                ;;
        esac
    done
fi
unset RUSTC_BOOTSTRAP
if [ -n "${INTELLIJ_ORIGINAL_RUSTC_BOOTSTRAP+x}" ]; then
    RUSTC_BOOTSTRAP=$INTELLIJ_ORIGINAL_RUSTC_BOOTSTRAP
    export RUSTC_BOOTSTRAP
fi
exec "$rustc" "$@"
"#;

#[cfg(unix)]
fn install_rustc_wrapper_script() -> Option<PathBuf> {
    let dir = RsPathManager::temp_plugin_dir_in_system();
    let path = dir.join("rustc-wrapper.sh");
    if std::fs::read_to_string(&path).is_ok_and(|it| it == RUSTC_WRAPPER_SCRIPT)
        && make_executable(&path)
    {
        return Some(path);
    }
    let install = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let staging = dir.join(format!("rustc-wrapper-{}.sh", std::process::id()));
        std::fs::write(&staging, RUSTC_WRAPPER_SCRIPT)?;
        if !make_executable(&staging) {
            return Err(std::io::Error::other("cannot make the script executable"));
        }
        std::fs::rename(&staging, &path)
    };
    match install() {
        Ok(()) => Some(path),
        Err(error) => {
            tracing::warn!(
                "Failed to install the rustc wrapper {}: {error}",
                path.display()
            );
            None
        }
    }
}

#[cfg(not(unix))]
fn install_rustc_wrapper_script() -> Option<PathBuf> {
    None
}

#[cfg(unix)]
fn make_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    let Ok(metadata) = path.metadata() else {
        return false;
    };
    let mut permissions = metadata.permissions();
    if permissions.mode() & 0o111 != 0 {
        return true;
    }
    permissions.set_mode(permissions.mode() | 0o755);
    match std::fs::set_permissions(path, permissions) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!("Failed to make {} executable: {error}", path.display());
            false
        }
    }
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories() {
        assert!(RsPathManager::temp_plugin_dir_in_system().ends_with(PLUGIN_DIR_NAME));
        if let Some(stdlib) = RsPathManager::stdlib_dependencies_dir() {
            assert!(stdlib.ends_with("rover/stdlib"));
        }
        assert_eq!(RsPathManager::native_helper(false), None);
    }

    #[cfg(unix)]
    #[test]
    fn wrapper_script_skips_cargo_check_only() {
        use std::process::Command;

        let wrapper = RsPathManager::build_script_wrapper(false).expect("no wrapper");
        let run = |args: &[&str], envs: &[(&str, &str)]| {
            Command::new(&wrapper)
                .arg("echo")
                .args(args)
                .envs(envs.iter().copied())
                .output()
                .expect("cannot run the wrapper")
                .stdout
        };
        assert!(run(&["--emit=dep-info,metadata"], &[]).is_empty());
        assert_eq!(
            run(&["--emit=metadata,link"], &[]),
            b"--emit=metadata,link\n"
        );
        assert_eq!(
            run(&["--emit=metadata"], &[("CARGO_CFG_TARGET_ARCH", "x86_64")]),
            b"--emit=metadata\n"
        );
    }
}
