//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/ToolchainUtil.kt

use std::env;

use camino::{Utf8Path, Utf8PathBuf};
use semver::Version;

pub trait ToolchainUtilStrExt {
    /// Parses a version that is known to be valid, like a version literal.
    fn parse_semver(&self) -> Version;
}

impl ToolchainUtilStrExt for str {
    fn parse_semver(&self) -> Version {
        Version::parse(self).unwrap_or_else(|_| panic!("Invalid version value: {self}"))
    }
}

pub trait ToolchainUtilPathExt {
    fn has_executable(&self, tool_name: &str) -> bool;

    fn path_to_executable(&self, tool_name: &str) -> Utf8PathBuf;
}

impl ToolchainUtilPathExt for Utf8Path {
    fn has_executable(&self, tool_name: &str) -> bool {
        is_executable(&self.path_to_executable(tool_name))
    }

    fn path_to_executable(&self, tool_name: &str) -> Utf8PathBuf {
        let exe_name = if cfg!(windows) {
            format!("{tool_name}.exe")
        } else {
            tool_name.to_owned()
        };
        absolute(&self.join(exe_name))
    }
}

/// Whether `path` is a file the current user may execute.
pub fn is_executable(path: &Utf8Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Makes `path` absolute against the current directory without touching the file system.
pub fn absolute(path: &Utf8Path) -> Utf8PathBuf {
    if path.is_absolute() {
        return path.to_owned();
    }
    std::path::absolute(path)
        .ok()
        .and_then(|it| Utf8PathBuf::from_path_buf(it).ok())
        .unwrap_or_else(|| path.to_owned())
}

/// Replaces a leading `~` in `path` with the home directory of the current user.
pub fn expand_user_home(path: &str) -> String {
    let Some(rest) = path.strip_prefix('~') else {
        return path.to_owned();
    };
    if !rest.is_empty() && !rest.starts_with(['/', '\\']) {
        return path.to_owned();
    }
    match env::home_dir().and_then(|home| home.to_str().map(str::to_owned)) {
        Some(home) => format!("{home}{rest}"),
        None => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_semver() {
        assert_eq!("1.56.0".parse_semver(), Version::new(1, 56, 0));
    }

    #[test]
    #[should_panic(expected = "Invalid version value: foo")]
    fn parse_invalid_semver() {
        "foo".parse_semver();
    }

    #[cfg(unix)]
    #[test]
    fn executables() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap();
        std::fs::write(dir.join("cargo"), "").unwrap();
        std::fs::write(dir.join("rustc"), "").unwrap();
        std::fs::set_permissions(dir.join("cargo"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        std::fs::create_dir(dir.join("rustup")).unwrap();

        assert_eq!(dir.path_to_executable("cargo"), dir.join("cargo"));
        assert!(dir.has_executable("cargo"));
        assert!(!dir.has_executable("rustc"));
        assert!(!dir.has_executable("rustup"));
        assert!(!dir.has_executable("rustfmt"));
    }

    #[test]
    fn expand_home() {
        let Some(home) = env::home_dir() else { return };
        let home = home.to_str().unwrap();
        assert_eq!(expand_user_home("~/.cargo"), format!("{home}/.cargo"));
        assert_eq!(expand_user_home("~"), home);
        assert_eq!(expand_user_home("~user/x"), "~user/x");
        assert_eq!(expand_user_home("/usr/bin"), "/usr/bin");
    }
}
