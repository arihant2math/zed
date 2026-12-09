//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/RsToolchainBase.kt

use std::fmt;
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::process::Command;
use std::sync::{Arc, LazyLock};

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::openapiext::general_command_line;
use rover_base::openapiext::rs_path_manager::RsPathManager;
use semver::Version;

use crate::cargo::CargoConstants;
use crate::util::{ToolchainUtilStrExt, absolute, is_executable};

use super::flavors::{get_applicable_flavors, get_flavor};
use super::tools::Cargo;
use super::{BacktraceMode, EnvironmentVariablesData, get_toolchain};

pub static MIN_SUPPORTED_TOOLCHAIN: LazyLock<Version> = LazyLock::new(|| "1.56.0".parse_semver());

/// Environment variable to unlock unstable features of rustc and cargo. It doesn't change the
/// real toolchain.
///
/// See [features.rs](https://github.com/rust-lang/cargo/blob/06ddf3557796038fd87743bd3b6530676e12e719/src/cargo/core/features.rs#L447).
pub const RUSTC_BOOTSTRAP: &str = "RUSTC_BOOTSTRAP";
pub const RUSTC_WRAPPER: &str = "RUSTC_WRAPPER";

/// Environment variable used to keep the original value of `RUSTC_BOOTSTRAP`, to be able to
/// restore it for subprocesses if needed.
pub const ORIGINAL_RUSTC_BOOTSTRAP: &str = "INTELLIJ_ORIGINAL_RUSTC_BOOTSTRAP";

/// A Rust toolchain: a directory with `cargo`, `rustc` and friends.
///
/// Toolchains are equal if their locations are equal.
pub trait RsToolchainBase: fmt::Debug + Send + Sync {
    fn location(&self) -> &Utf8Path;

    fn presentable_location(&self) -> String {
        self.path_to_executable(Cargo::NAME).into_string()
    }

    fn file_separator(&self) -> &str;

    fn execution_timeout_in_milliseconds(&self) -> u64;

    fn looks_like_valid_toolchain(&self) -> bool {
        get_flavor(self.location()).is_some()
    }

    /// Patches `command_line` to make it runnable in a remote context.
    fn patch_command_line(&self, command_line: Command, with_sudo: bool) -> Command;

    fn to_local_path(&self, remote_path: &str) -> String;

    fn to_remote_path(&self, local_path: &str) -> String;

    fn expand_user_home(&self, remote_path: &str) -> String;

    fn get_executable_name(&self, tool_name: &str) -> String;

    /// The path to an executable of the toolchain itself.
    fn path_to_executable(&self, tool_name: &str) -> Utf8PathBuf;

    /// The path to an executable installed with `cargo install`.
    fn path_to_cargo_executable(&self, tool_name: &str) -> Utf8PathBuf {
        // Binaries installed by `cargo install` (e.g. Grcov, Evcxr) are placed in ~/.cargo/bin
        // by default: https://doc.rust-lang.org/cargo/commands/cargo-install.html
        // But the toolchain root may be different (e.g. on Arch Linux it is usually /usr/bin)
        let exe_path = self.path_to_executable(tool_name);
        if exe_path.exists() {
            return exe_path;
        }
        let cargo_bin = self.expand_user_home("~/.cargo/bin");
        let exe_name = self.get_executable_name(tool_name);
        Utf8PathBuf::from(cargo_bin).join(exe_name)
    }

    fn has_executable(&self, exec: &str) -> bool;

    fn has_cargo_executable(&self, exec: &str) -> bool;

    /// A command running `executable` with `parameters` the way the user expects tools of
    /// this toolchain to be run: with ANSI output, the requested backtrace mode and the
    /// user-defined environment.
    #[allow(clippy::too_many_arguments)]
    fn create_general_command_line(
        &self,
        executable: &Utf8Path,
        working_directory: &Utf8Path,
        redirect_input_from: Option<&Utf8Path>,
        backtrace_mode: BacktraceMode,
        environment_variables: &EnvironmentVariablesData,
        parameters: &[String],
        with_sudo: bool,
        patch_to_remote: bool,
    ) -> Command {
        let parameters: Vec<&str> = parameters.iter().map(String::as_str).collect();
        let mut command_line =
            general_command_line(executable.as_std_path(), with_sudo, &parameters);
        command_line.current_dir(working_directory);
        if let Some(input) = redirect_input_from {
            #[allow(
                clippy::disallowed_methods,
                reason = "the command is run by the caller"
            )]
            match File::open(input) {
                Ok(file) => {
                    command_line.stdin(file);
                }
                Err(error) => tracing::warn!("Failed to open `{input}` for process input: {error}"),
            }
        }
        if !environment_variables.is_pass_parent_envs {
            command_line.env_clear();
        }
        command_line.env("TERM", "ansi");
        match backtrace_mode {
            BacktraceMode::Short => {
                command_line.env(CargoConstants::RUST_BACKTRACE_ENV_VAR, "short");
            }
            BacktraceMode::Full => {
                command_line.env(CargoConstants::RUST_BACKTRACE_ENV_VAR, "full");
            }
            BacktraceMode::No => {}
        }
        environment_variables.configure_command_line(&mut command_line, false);

        if patch_to_remote {
            command_line = self.patch_command_line(command_line, with_sudo);
        }
        command_line
    }
}

impl PartialEq for dyn RsToolchainBase {
    fn eq(&self, other: &dyn RsToolchainBase) -> bool {
        self.location() == other.location()
    }
}

impl Eq for dyn RsToolchainBase {}

impl Hash for dyn RsToolchainBase {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.location().hash(state);
    }
}

/// The proc macro expander executable of `toolchain` with the given sysroot: the
/// `rust-analyzer-proc-macro-srv` shipped with the toolchain, or the embedded native helper.
pub fn find_proc_macro_expander_executable_path(
    toolchain: &dyn RsToolchainBase,
    sysroot: &str,
) -> Option<Utf8PathBuf> {
    let binary_name = toolchain.get_executable_name("rust-analyzer-proc-macro-srv");
    let expander_path = Utf8Path::new(sysroot).join("libexec").join(binary_name);
    if is_executable(&expander_path) {
        return Some(expander_path);
    }
    RsPathManager::native_helper(false).and_then(|it| Utf8PathBuf::from_path_buf(it).ok())
}

/// Finds a toolchain in one of the standard locations.
pub fn suggest() -> Option<Arc<dyn RsToolchainBase>> {
    get_applicable_flavors()
        .into_iter()
        .flat_map(|flavor| flavor.suggest_home_paths())
        .find_map(|path| get_toolchain(&absolute(&path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_toolchain_is_valid() {
        if let Some(toolchain) = suggest() {
            assert!(toolchain.looks_like_valid_toolchain());
            assert!(toolchain.location().is_absolute());
        }
    }

    #[test]
    fn min_supported_toolchain() {
        assert_eq!(*MIN_SUPPORTED_TOOLCHAIN, Version::new(1, 56, 0));
    }
}
