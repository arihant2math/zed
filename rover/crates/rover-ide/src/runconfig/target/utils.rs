//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/target/Utils.kt

use std::io;
use std::process::{Child, Command};

use rover_cargo::util::parameters_list_util::ParametersListUtil;

use crate::runconfig::command::CargoCommandConfiguration;

/// Where the project of a run configuration with a remote run target is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildTarget {
    Local,
    Remote,
}

impl BuildTarget {
    pub fn is_local(self) -> bool {
        self == BuildTarget::Local
    }

    pub fn is_remote(self) -> bool {
        self == BuildTarget::Remote
    }
}

/// A named environment commands can be run in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetEnvironmentConfiguration {
    pub name: String,
    pub language_runtime: Option<RsLanguageRuntimeConfiguration>,
}

/// The Rust toolchain of a target environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RsLanguageRuntimeConfiguration {
    pub rustc_path: String,
    pub cargo_path: String,
    /// Extra arguments of the local build preceding a run in the target environment.
    pub local_build_args: String,
}

pub trait UtilsCargoCommandConfigurationExt {
    /// The environment named by the configuration's run target among `targets`.
    fn target_environment<'a>(
        &self,
        targets: &'a [TargetEnvironmentConfiguration],
    ) -> Option<&'a TargetEnvironmentConfiguration>;

    /// Extra arguments for a local build that precedes a run in a remote target environment.
    fn local_build_args_for_remote_run(
        &self,
        targets: &[TargetEnvironmentConfiguration],
    ) -> Vec<String>;
}

impl UtilsCargoCommandConfigurationExt for CargoCommandConfiguration {
    fn target_environment<'a>(
        &self,
        targets: &'a [TargetEnvironmentConfiguration],
    ) -> Option<&'a TargetEnvironmentConfiguration> {
        let target_name = self.default_target_name()?;
        targets.iter().find(|it| it.name == target_name)
    }

    fn local_build_args_for_remote_run(
        &self,
        targets: &[TargetEnvironmentConfiguration],
    ) -> Vec<String> {
        if !self.has_remote_target() || !self.build_target.is_local() {
            return Vec::new();
        }
        let local_build_args = self
            .target_environment(targets)
            .and_then(|it| it.language_runtime.as_ref())
            .map_or("", |it| it.local_build_args.as_str());
        ParametersListUtil::parse(local_build_args)
    }
}

pub trait UtilsCommandExt {
    /// Starts the command, in `config` if given. Commands are run where `rover-lsp` runs, so a
    /// target environment only contributes the toolchain configured in its language runtime.
    fn start_process(
        &mut self,
        config: Option<&TargetEnvironmentConfiguration>,
    ) -> io::Result<Child>;
}

impl UtilsCommandExt for Command {
    fn start_process(
        &mut self,
        config: Option<&TargetEnvironmentConfiguration>,
    ) -> io::Result<Child> {
        let Some(config) = config else {
            return self.spawn();
        };

        if let Some(runtime) = &config.language_runtime {
            if let Some(rustc_path) = nullize(&runtime.rustc_path) {
                self.env("RUSTC", rustc_path);
            }
            if let Some(cargo_path) = nullize(&runtime.cargo_path) {
                self.env("CARGO", cargo_path);
            }
        }

        tracing::debug!("Executing command: `{}`", command_presentation(self));
        self.spawn()
    }
}

fn nullize(value: &str) -> Option<&str> {
    (!value.trim().is_empty()).then_some(value)
}

fn command_presentation(command: &Command) -> String {
    std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|it| it.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime(local_build_args: &str) -> TargetEnvironmentConfiguration {
        TargetEnvironmentConfiguration {
            name: "remote".to_owned(),
            language_runtime: Some(RsLanguageRuntimeConfiguration {
                rustc_path: "/opt/rust/bin/rustc".to_owned(),
                cargo_path: "  ".to_owned(),
                local_build_args: local_build_args.to_owned(),
            }),
        }
    }

    #[test]
    fn build_target_predicates() {
        assert!(BuildTarget::Local.is_local());
        assert!(!BuildTarget::Local.is_remote());
        assert!(BuildTarget::Remote.is_remote());
        assert!(!BuildTarget::Remote.is_local());
    }

    #[test]
    fn nullize_blank() {
        assert_eq!(nullize(""), None);
        assert_eq!(nullize(" \t"), None);
        assert_eq!(nullize(" a "), Some(" a "));
    }

    #[test]
    fn presentation_joins_program_and_args() {
        let mut command = Command::new("cargo");
        command.args(["build", "--release"]);
        assert_eq!(command_presentation(&command), "cargo build --release");
    }

    #[test]
    fn start_process_sets_runtime_toolchain() {
        let mut command = Command::new("true");
        let _ = command.start_process(Some(&runtime("")));
        let envs = command.get_envs().collect::<Vec<_>>();
        assert!(envs.contains(&("RUSTC".as_ref(), Some("/opt/rust/bin/rustc".as_ref()))));
        assert!(!envs.iter().any(|(key, _)| *key == "CARGO"));
    }
}
