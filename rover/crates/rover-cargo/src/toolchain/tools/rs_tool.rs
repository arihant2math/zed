//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/tools/RsTool.kt

use std::ffi::OsStr;
use std::process::Command;
use std::sync::Arc;

use camino::Utf8Path;
use rover_base::openapiext::CommandLineExt;

use crate::toolchain::RsToolchainBase;

/// An executable of a toolchain.
///
/// Tools shipped with the toolchain (rustup components) are located with
/// [`RsToolchainBase::path_to_executable`]; binaries installed with `cargo install` with
/// [`RsToolchainBase::path_to_cargo_executable`].
pub trait RsTool {
    fn toolchain(&self) -> &Arc<dyn RsToolchainBase>;

    fn executable(&self) -> &Utf8Path;

    fn create_base_command_line<P, K, V>(
        &self,
        parameters: impl IntoIterator<Item = P>,
        working_directory: Option<&Utf8Path>,
        environment: impl IntoIterator<Item = (K, V)>,
    ) -> Command
    where
        P: AsRef<OsStr>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
        Self: Sized,
    {
        let mut command_line = Command::new(self.executable());
        command_line
            .with_work_directory(working_directory.map(Utf8Path::as_std_path))
            .args(parameters)
            .envs(environment);
        self.toolchain().patch_command_line(command_line, false)
    }
}

/// No additional environment variables.
pub const NO_ENV: [(&str, &str); 0] = [];
