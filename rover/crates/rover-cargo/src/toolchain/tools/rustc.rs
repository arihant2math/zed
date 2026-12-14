//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/tools/Rustc.kt

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::cancel::CancellationToken;
use rover_base::openapiext::{CommandLineExt, ProcessListener, RsProcessResult};

use crate::cargo::CfgOptions;
use crate::toolchain::RsToolchainBase;
use crate::toolchain::impl_::{RustcVersion, parse_rustc_version};
use crate::toolchain::rs_toolchain_base::RUSTC_BOOTSTRAP;

use super::{NO_ENV, RsTool};

pub trait RustcExt {
    fn rustc(&self) -> Rustc;
}

impl RustcExt for Arc<dyn RsToolchainBase> {
    fn rustc(&self) -> Rustc {
        Rustc::new(self.clone())
    }
}

#[derive(Debug, Clone)]
pub struct Rustc {
    toolchain: Arc<dyn RsToolchainBase>,
    executable: Utf8PathBuf,
}

impl RsTool for Rustc {
    fn toolchain(&self) -> &Arc<dyn RsToolchainBase> {
        &self.toolchain
    }

    fn executable(&self) -> &Utf8Path {
        &self.executable
    }
}

impl Rustc {
    pub const NAME: &str = "rustc";

    pub fn new(toolchain: Arc<dyn RsToolchainBase>) -> Rustc {
        let executable = toolchain.path_to_executable(Rustc::NAME);
        Rustc {
            toolchain,
            executable,
        }
    }

    pub fn query_version(&self, working_directory: Option<&Utf8Path>) -> Option<RustcVersion> {
        let output = self
            .create_base_command_line(["--version", "--verbose"], working_directory, NO_ENV)
            .execute_with_timeout(Some(self.toolchain.execution_timeout_in_milliseconds()))?;
        parse_rustc_version(&output.stdout_lines())
    }

    pub fn query_version_with_listener(
        &self,
        working_directory: &Utf8Path,
        owner: &CancellationToken,
        listener: &dyn ProcessListener,
    ) -> RsProcessResult<Option<RustcVersion>> {
        self.create_base_command_line(["--version", "--verbose"], Some(working_directory), NO_ENV)
            .execute(owner, None, None, Some(listener))
            .map(|output| parse_rustc_version(&output.stdout_lines()))
    }

    pub fn get_sysroot(&self, project_directory: &Utf8Path) -> Option<String> {
        let output = self
            .create_base_command_line(["--print", "sysroot"], Some(project_directory), NO_ENV)
            .execute_with_timeout(Some(TIMEOUT_MS))?;
        if !output.is_success() {
            return None;
        }
        Some(self.toolchain.to_local_path(output.stdout.trim()))
    }

    pub fn get_stdlib_path_from_sysroot(
        &self,
        project_directory: &Utf8Path,
    ) -> Option<Utf8PathBuf> {
        let sysroot = self.get_sysroot(project_directory)?;
        Some(Utf8PathBuf::from(sysroot).join("lib/rustlib/src/rust"))
    }

    /// The stdlib sources of the toolchain, if they are installed.
    pub fn get_stdlib_from_sysroot(&self, project_directory: &Utf8Path) -> Option<Utf8PathBuf> {
        self.get_stdlib_path_from_sysroot(project_directory)
            .filter(|it| it.exists())
    }

    fn get_raw_cfg_option(&self, project_directory: Option<&Utf8Path>) -> Option<Vec<String>> {
        let output = self
            .create_base_command_line(
                ["--print", "cfg"],
                project_directory,
                [(RUSTC_BOOTSTRAP, "1")],
            )
            .execute_with_timeout(Some(TIMEOUT_MS))?;
        output.is_success().then(|| {
            output
                .stdout_lines()
                .into_iter()
                .map(str::to_owned)
                .collect()
        })
    }

    pub fn get_cfg_options(&self, project_directory: Option<&Utf8Path>) -> CfgOptions {
        // Running `cargo rustc -- --print cfg` fails in projects with multiple targets, and
        // selecting a single target would compile the whole project.
        // This doesn't take target specific cfg options into account when cross compiling.
        let raw_cfg_options = self
            .get_raw_cfg_option(project_directory)
            .unwrap_or_default();
        CfgOptions::parse(&raw_cfg_options)
    }

    /// The `cfg` options of `target`, a built-in target or the path to a custom target
    /// specification, or of the host without a target, when compiling with `rustflags`.
    pub fn get_cfg_options_for_target(
        &self,
        target: Option<&str>,
        rustflags: &[String],
        project_directory: Option<&Utf8Path>,
    ) -> Option<CfgOptions> {
        let mut parameters = vec!["--print", "cfg"];
        if let Some(target) = target {
            parameters.extend(["--target", target, "-Z", "unstable-options"]);
        }
        parameters.extend(rustflags.iter().map(String::as_str));
        let output = self
            .create_base_command_line(parameters, project_directory, [(RUSTC_BOOTSTRAP, "1")])
            .execute_with_timeout(Some(TIMEOUT_MS))?;
        output
            .is_success()
            .then(|| CfgOptions::parse(&output.stdout_lines()))
    }

    pub fn get_targets(&self, project_directory: Option<&Utf8Path>) -> Option<Vec<String>> {
        let output = self
            .create_base_command_line(["--print", "target-list"], project_directory, NO_ENV)
            .execute_with_timeout(Some(TIMEOUT_MS))?;
        output
            .is_success()
            .then(|| output.stdout.trim().lines().map(str::to_owned).collect())
    }
}

const TIMEOUT_MS: u64 = 10000;

#[cfg(all(test, unix))]
mod tests {
    use rover_base::openapiext::ProcessOutputType;

    use super::*;
    use crate::toolchain::rs_local_toolchain::tests::FakeToolchain;

    struct CountingListener(std::sync::atomic::AtomicUsize);

    impl ProcessListener for CountingListener {
        fn on_text_available(&self, _text: &str, _output_type: ProcessOutputType) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    #[test]
    fn queries() {
        let fake = FakeToolchain::new();
        let rustc = fake.toolchain.rustc();
        let dir = fake.path();

        let version = rustc.query_version(Some(dir)).unwrap();
        assert_eq!(version.semver, semver::Version::new(1, 70, 0));
        assert_eq!(version.host, "x86_64-unknown-linux-gnu");

        let listener = CountingListener(Default::default());
        let version = rustc
            .query_version_with_listener(dir, &CancellationToken::never(), &listener)
            .unwrap();
        assert!(version.is_some());
        assert_eq!(listener.0.into_inner(), 6);

        let sysroot = fake.bin().join("sysroot");
        assert_eq!(rustc.get_sysroot(dir).as_deref(), Some(sysroot.as_str()));
        assert_eq!(
            rustc.get_stdlib_from_sysroot(dir),
            Some(sysroot.join("lib/rustlib/src/rust"))
        );

        let cfg_options = rustc.get_cfg_options(Some(dir));
        assert_eq!(
            cfg_options,
            CfgOptions::parse(&["unix", "target_os=\"linux\"", "bootstrap"])
        );

        let flags = ["--cfg", "board", "-C", "target-cpu=cortex-m7"].map(str::to_owned);
        assert_eq!(
            rustc.get_cfg_options_for_target(Some("thumbv7em-none-eabihf"), &flags, Some(dir)),
            Some(CfgOptions::parse(&[
                "target_os=\"none\"",
                "target_arch=\"arm\"",
                "board"
            ]))
        );
        assert_eq!(
            rustc.get_cfg_options_for_target(Some("thumbv7em-none-eabihf"), &[], Some(dir)),
            None
        );

        assert_eq!(
            rustc.get_targets(None).unwrap(),
            ["x86_64-unknown-linux-gnu", "wasm32-unknown-unknown"]
        );
    }
}
