//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/RsPathManager.kt

use std::env;
use std::path::{Path, PathBuf};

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
}
