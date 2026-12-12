//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/tools/Rustup.kt

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::bundle::RsBundle;
use rover_base::cancel::CancellationToken;
use rover_base::notifications::{Notification, NotificationSeverity, NotificationSink};
use rover_base::openapiext::{
    CommandLineExt, ProcessListener, ProcessOutput, RsProcessResult, RsProcessResultExt,
};

use crate::toolchain::RsToolchainBase;
use crate::util::DownloadResult;

use super::{NO_ENV, RsTool, RustcExt};

/// Keeps queries from installing a missing toolchain (rustup 1.28+ installs the active toolchain
/// on demand), which would block toolchain detection on a download.
const QUERY_ENV: [(&str, &str); 1] = [("RUSTUP_AUTO_INSTALL", "0")];

/// The target of `wasm-pack` builds.
pub(crate) const WASM_TARGET: &str = "wasm32-unknown-unknown";

pub trait RustupExt {
    fn is_rustup_available(&self) -> bool;

    fn rustup(&self, cargo_project_directory: &Utf8Path) -> Option<Rustup>;
}

impl RustupExt for Arc<dyn RsToolchainBase> {
    fn is_rustup_available(&self) -> bool {
        self.has_executable(Rustup::NAME)
    }

    fn rustup(&self, cargo_project_directory: &Utf8Path) -> Option<Rustup> {
        if !self.is_rustup_available() {
            return None;
        }
        Some(Rustup::new(self.clone(), cargo_project_directory))
    }
}

#[derive(Debug, Clone)]
pub struct Rustup {
    toolchain: Arc<dyn RsToolchainBase>,
    executable: Utf8PathBuf,
    project_directory: Utf8PathBuf,
}

impl RsTool for Rustup {
    fn toolchain(&self) -> &Arc<dyn RsToolchainBase> {
        &self.toolchain
    }

    fn executable(&self) -> &Utf8Path {
        &self.executable
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct RustupComponent {
    pub name: String,
    pub is_installed: bool,
}

impl RustupComponent {
    pub fn from(line: &str) -> RustupComponent {
        let (name, is_installed) = parse_list_line(line);
        RustupComponent { name, is_installed }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct RustupTarget {
    pub name: String,
    pub is_installed: bool,
}

impl RustupTarget {
    pub fn from(line: &str) -> RustupTarget {
        let (name, is_installed) = parse_list_line(line);
        RustupTarget { name, is_installed }
    }
}

/// Parses a line of `rustup component list` or `rustup target list`, e.g.
/// `rust-src (installed)`.
fn parse_list_line(line: &str) -> (String, bool) {
    let (name, status) = line.split_once(' ').unwrap_or((line, line));
    (
        name.to_owned(),
        matches!(status, "(installed)" | "(default)"),
    )
}

impl Rustup {
    pub const NAME: &str = "rustup";

    pub fn new(toolchain: Arc<dyn RsToolchainBase>, project_directory: &Utf8Path) -> Rustup {
        let executable = toolchain.path_to_executable(Rustup::NAME);
        Rustup {
            toolchain,
            executable,
            project_directory: project_directory.to_owned(),
        }
    }

    fn list_lines(&self, parameters: [&str; 2]) -> Vec<String> {
        self.create_base_command_line(parameters, Some(&self.project_directory), QUERY_ENV)
            .execute_with_timeout(Some(self.toolchain.execution_timeout_in_milliseconds()))
            .map(|output| {
                output
                    .stdout_lines()
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn list_components(&self) -> Vec<RustupComponent> {
        self.list_lines(["component", "list"])
            .iter()
            .map(|it| RustupComponent::from(it))
            .collect()
    }

    fn list_targets(&self) -> Vec<RustupTarget> {
        self.list_lines(["target", "list"])
            .iter()
            .map(|it| RustupTarget::from(it))
            .collect()
    }

    /// Installs the `rust-src` component if needed and returns the stdlib sources.
    pub fn download_stdlib(
        &self,
        owner: Option<&CancellationToken>,
        listener: Option<&dyn ProcessListener>,
    ) -> DownloadResult<Utf8PathBuf> {
        // Sometimes we have stdlib but don't have write access to install it (for example,
        // GitHub workflows)
        if self.need_install_component("rust-src") {
            let mut command_line = self.create_base_command_line(
                ["component", "add", "rust-src"],
                Some(&self.project_directory),
                NO_ENV,
            );
            let download_process_output = match owner {
                None => command_line.execute_with_timeout(None),
                Some(owner) => match command_line
                    .execute(owner, None, None, listener)
                    .ignore_exit_code()
                {
                    Ok(output) => Some(output),
                    Err(error) => {
                        let message = RsBundle::message(
                            "notification.content.rustup.failed2",
                            &[&error.to_string()],
                        );
                        tracing::warn!("{message}");
                        return DownloadResult::Err(message);
                    }
                },
            };

            if !download_process_output
                .as_ref()
                .is_some_and(ProcessOutput::is_success)
            {
                let stderr = download_process_output
                    .map(|it| it.stderr)
                    .unwrap_or_default();
                let message = RsBundle::message("notification.content.rustup.failed2", &[&stderr]);
                tracing::warn!("{message}");
                return DownloadResult::Err(message);
            }
        }

        let Some(sources) = self
            .toolchain
            .rustc()
            .get_stdlib_from_sysroot(&self.project_directory)
        else {
            return DownloadResult::Err(RsBundle::message(
                "notification.content.failed.to.find.stdlib.in.sysroot",
                &[],
            ));
        };
        tracing::info!("stdlib path: {sources}");
        DownloadResult::Ok(sources)
    }

    pub fn download_component(
        &self,
        owner: &CancellationToken,
        component_name: &str,
    ) -> DownloadResult<()> {
        let result = self
            .create_base_command_line(
                ["component", "add", component_name],
                Some(&self.project_directory),
                NO_ENV,
            )
            .execute(owner, None, None, None);
        convert_result(result)
    }

    pub fn download_target(
        &self,
        owner: &CancellationToken,
        target_name: &str,
    ) -> DownloadResult<()> {
        let result = self
            .create_base_command_line(
                ["target", "add", target_name],
                Some(&self.project_directory),
                NO_ENV,
            )
            .execute(owner, None, None, None);
        convert_result(result)
    }

    pub fn active_toolchain_name(&self) -> Option<String> {
        let output = self
            .create_base_command_line(
                ["show", "active-toolchain"],
                Some(&self.project_directory),
                QUERY_ENV,
            )
            .execute_with_timeout(Some(self.toolchain.execution_timeout_in_milliseconds()))?;
        if !output.is_success() {
            return None;
        }
        parse_active_toolchain_name(&output.stdout)
    }

    fn need_install_component(&self, component_name: &str) -> bool {
        self.list_components()
            .into_iter()
            .find(|it| it.name.starts_with(component_name))
            .is_some_and(|it| !it.is_installed)
    }

    fn need_install_target(&self, target_name: &str) -> bool {
        self.list_targets()
            .into_iter()
            .find(|it| it.name == target_name)
            .is_some_and(|it| !it.is_installed)
    }

    pub fn check_need_install_clippy(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        cargo_project_directory: &Utf8Path,
        notifications: &dyn NotificationSink,
    ) -> bool {
        Rustup::check_need_install_component(
            toolchain,
            cargo_project_directory,
            "clippy",
            None,
            notifications,
        )
    }

    pub fn check_need_install_rustfmt(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        cargo_project_directory: &Utf8Path,
        notifications: &dyn NotificationSink,
    ) -> bool {
        Rustup::check_need_install_component(
            toolchain,
            cargo_project_directory,
            "rustfmt",
            None,
            notifications,
        )
    }

    pub fn check_need_install_llvm_tools(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        cargo_project_directory: &Utf8Path,
        notifications: &dyn NotificationSink,
    ) -> bool {
        Rustup::check_need_install_component(
            toolchain,
            cargo_project_directory,
            "llvm-tools-preview",
            Some("llvm-tools"),
            notifications,
        )
    }

    pub fn check_need_install_wasm_target(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        cargo_project_directory: &Utf8Path,
        notifications: &dyn NotificationSink,
    ) -> bool {
        Rustup::check_need_install_target(
            toolchain,
            cargo_project_directory,
            WASM_TARGET,
            notifications,
        )
    }

    /// Whether the component should be installed, notifying the user if so. Nothing needs to
    /// be installed if the component is already installed, if there is no rustup, or if rustup
    /// doesn't know this component.
    fn check_need_install_component(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        cargo_project_directory: &Utf8Path,
        component_name: &str,
        component_presentable_name: Option<&str>,
        notifications: &dyn NotificationSink,
    ) -> bool {
        let Some(rustup) = toolchain.and_then(|it| it.rustup(cargo_project_directory)) else {
            return false;
        };
        let need_install = rustup.need_install_component(component_name);

        if need_install {
            let presentable_name = component_presentable_name
                .map(str::to_owned)
                .unwrap_or_else(|| capitalize(component_name));
            notifications.notify(
                Notification::new(
                    "",
                    RsBundle::message("notification.content.not.installed", &[&presentable_name]),
                    NotificationSeverity::Error,
                )
                .with_action(
                    format!("InstallComponentAction:{cargo_project_directory}:{component_name}"),
                    RsBundle::message("action.install.text", &[]),
                ),
            );
        }

        need_install
    }

    pub fn check_need_install_target(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        cargo_project_directory: &Utf8Path,
        target_name: &str,
        notifications: &dyn NotificationSink,
    ) -> bool {
        let Some(rustup) = toolchain.and_then(|it| it.rustup(cargo_project_directory)) else {
            return false;
        };
        let need_install = rustup.need_install_target(target_name);

        if need_install {
            notifications.notify(
                Notification::new(
                    "",
                    RsBundle::message("notification.content.target.not.installed", &[&target_name]),
                    NotificationSeverity::Error,
                )
                .with_action(
                    format!("InstallTargetAction:{cargo_project_directory}:{target_name}"),
                    RsBundle::message("action.install.text", &[]),
                ),
            );
        }

        need_install
    }
}

/// Extracts the toolchain name from the output of `rustup show active-toolchain` or `rustup show`.
///
/// Before rustup 1.28 the reason is given in parentheses:
///  - `1.48.0-x86_64-apple-darwin (default)`
///  - `stable-x86_64-apple-darwin (overridden by '/path/to/rust-toolchain.toml')`
///  - `nightly-x86_64-apple-darwin (directory override for '/path/to/override/dir')`
///
/// Since rustup 1.28 it may follow the name, on the same line or on the next one, and
/// `rustup show` lists it as `name: stable-x86_64-apple-darwin`:
///  - `stable-x86_64-apple-darwin active because: it's the default toolchain`
///  - `stable-x86_64-apple-darwin (active, default)`
fn parse_active_toolchain_name(stdout: &str) -> Option<String> {
    let lines = stdout.lines().map(str::trim).filter(|it| !it.is_empty());
    let name_line = lines.clone().find_map(|it| it.strip_prefix("name:"));
    let line = match name_line {
        Some(name) => name,
        None => lines
            .filter(|it| !is_diagnostic_line(it))
            .find(|it| !it.starts_with("active because:"))?,
    };
    let line = line
        .split_once(" active because:")
        .map_or(line, |(name, _)| name);
    let line = line.split_once(" (").map_or(line, |(name, _)| name);
    let name = line.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn is_diagnostic_line(line: &str) -> bool {
    ["info:", "warn:", "warning:", "error:"]
        .iter()
        .any(|prefix| line.starts_with(prefix))
}

fn convert_result(result: RsProcessResult<ProcessOutput>) -> DownloadResult<()> {
    match result {
        Ok(_) => DownloadResult::Ok(()),
        Err(error) => {
            let message =
                RsBundle::message("notification.content.rustup.failed", &[&error.to_string()]);
            tracing::warn!("{message}");
            DownloadResult::Err(message)
        }
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_lines() {
        assert_eq!(
            RustupComponent::from("rust-src (installed)"),
            RustupComponent {
                name: "rust-src".to_owned(),
                is_installed: true
            }
        );
        assert!(RustupComponent::from("rustc-x86_64-unknown-linux-gnu (default)").is_installed);
        assert!(!RustupComponent::from("clippy-x86_64-unknown-linux-gnu").is_installed);
        assert_eq!(RustupComponent::from("clippy").name, "clippy");
        let target = RustupTarget::from("wasm32-unknown-unknown");
        assert_eq!(target.name, WASM_TARGET);
        assert!(!target.is_installed);
    }

    fn active(stdout: &str) -> Option<String> {
        parse_active_toolchain_name(stdout)
    }

    #[test]
    fn active_toolchain_name_before_rustup_1_28() {
        assert_eq!(
            active("1.48.0-x86_64-apple-darwin (default)\n").as_deref(),
            Some("1.48.0-x86_64-apple-darwin")
        );
        assert_eq!(
            active("stable-x86_64-apple-darwin (overridden by '/path/to/rust-toolchain.toml')")
                .as_deref(),
            Some("stable-x86_64-apple-darwin")
        );
        assert_eq!(
            active("nightly-x86_64-apple-darwin (directory override for '/path/to/dir')")
                .as_deref(),
            Some("nightly-x86_64-apple-darwin")
        );
        assert_eq!(active("nightly\n").as_deref(), Some("nightly"));
    }

    #[test]
    fn active_toolchain_name_since_rustup_1_28() {
        assert_eq!(
            active("stable-x86_64-unknown-linux-gnu active because: it's the default toolchain\n")
                .as_deref(),
            Some("stable-x86_64-unknown-linux-gnu")
        );
        assert_eq!(
            active("stable-x86_64-unknown-linux-gnu (active, default)\n").as_deref(),
            Some("stable-x86_64-unknown-linux-gnu")
        );
        assert_eq!(
            active(
                "ferrocene\nactive because: overridden by '/p/rust-toolchain.toml'\n\
                 compiler: rustc 1.83.0 (90b35a623 2024-11-26) (Ferrocene by Ferrous Systems)\n\
                 path: /home/user/.local/share/criticalup/toolchains/0123abcd\n"
            )
            .as_deref(),
            Some("ferrocene")
        );
        assert_eq!(
            active(
                "info: syncing channel updates for 'stable-x86_64-unknown-linux-gnu'\n\
                 stable-x86_64-unknown-linux-gnu active because: overridden by environment variable RUSTUP_TOOLCHAIN\n"
            )
            .as_deref(),
            Some("stable-x86_64-unknown-linux-gnu")
        );
    }

    #[test]
    fn active_toolchain_name_from_rustup_show() {
        let stdout = "Default host: x86_64-unknown-linux-gnu
rustup home:  /home/user/.rustup

installed toolchains
--------------------
stable-x86_64-unknown-linux-gnu (active, default)
nightly-x86_64-unknown-linux-gnu

active toolchain
----------------
name: nightly-x86_64-unknown-linux-gnu
active because: overridden by '/p/rust-toolchain.toml'
installed targets:
  x86_64-unknown-linux-gnu
";
        assert_eq!(
            active(stdout).as_deref(),
            Some("nightly-x86_64-unknown-linux-gnu")
        );
        assert_eq!(active(""), None);
        assert_eq!(active("\n  \n"), None);
    }

    #[test]
    fn capitalize_names() {
        assert_eq!(capitalize("clippy"), "Clippy");
        assert_eq!(capitalize(""), "");
    }
}

#[cfg(all(test, unix))]
mod process_tests {
    use rover_base::notifications::RecordingNotificationSink;

    use super::*;
    use crate::toolchain::rs_local_toolchain::tests::FakeToolchain;

    #[test]
    fn rustup() {
        let fake = FakeToolchain::new();
        let toolchain = &fake.toolchain;
        assert!(toolchain.is_rustup_available());
        let rustup = toolchain.rustup(fake.path()).unwrap();

        assert_eq!(
            rustup.active_toolchain_name().as_deref(),
            Some("stable-x86_64-unknown-linux-gnu")
        );
        assert!(rustup.need_install_component("clippy"));
        assert!(!rustup.need_install_component("rustfmt"));
        assert!(!rustup.need_install_component("miri"));
        assert!(rustup.need_install_target(WASM_TARGET));
        assert!(!rustup.need_install_target("x86_64-unknown-linux-gnu"));

        let owner = CancellationToken::never();
        assert_eq!(
            rustup.download_target(&owner, WASM_TARGET),
            DownloadResult::Ok(())
        );
        let error = rustup.download_component(&owner, "clippy");
        assert!(
            error
                .err()
                .unwrap()
                .starts_with("rustup failed: `Execution failed (exit code 1).")
        );

        let stdlib = fake.bin().join("sysroot/lib/rustlib/src/rust");
        assert_eq!(
            rustup.download_stdlib(None, None),
            DownloadResult::Ok(stdlib.clone())
        );
        assert_eq!(
            rustup.download_stdlib(Some(&owner), None),
            DownloadResult::Ok(stdlib)
        );
    }

    #[test]
    fn check_need_install() {
        let fake = FakeToolchain::new();
        let sink = RecordingNotificationSink::default();

        assert!(Rustup::check_need_install_clippy(
            Some(&fake.toolchain),
            fake.path(),
            &sink
        ));
        let notifications = sink.take();
        assert_eq!(notifications.len(), 1);
        assert_eq!(notifications[0].content, "Clippy is not installed");
        assert_eq!(notifications[0].severity, NotificationSeverity::Error);

        assert!(!Rustup::check_need_install_rustfmt(
            Some(&fake.toolchain),
            fake.path(),
            &sink
        ));
        assert!(!Rustup::check_need_install_llvm_tools(
            Some(&fake.toolchain),
            fake.path(),
            &sink
        ));
        assert!(sink.take().is_empty());

        assert!(Rustup::check_need_install_wasm_target(
            Some(&fake.toolchain),
            fake.path(),
            &sink
        ));
        assert_eq!(
            sink.take()[0].content,
            "wasm32-unknown-unknown target is not installed"
        );

        assert!(!Rustup::check_need_install_clippy(None, fake.path(), &sink));
    }
}
