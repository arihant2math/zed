//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/command/CargoCommandConfiguration.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/RsCommandConfiguration.kt

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::bundle::RsBundle;
use rover_base::experiments::RsExperiments;
use rover_base::openapiext::{is_feature_enabled, is_unit_test_mode};
use rover_base::stdext::UtilsStrExt;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::{RustProjectSettingsService, toolchain};
use rover_cargo::project::workspace::{Package, Target};
use rover_cargo::toolchain::tools::{
    RustupExt, TEST_NOCAPTURE_ENABLED, find_cargo_package, find_cargo_targets,
};
use rover_cargo::toolchain::{
    BacktraceMode, CargoCommandLine, EnvironmentVariablesData, RsToolchainBase, RustChannel,
};
use rover_cargo::util::ParametersListUtil;
use rover_db::RoverDb;
use std::sync::atomic::Ordering;

use crate::runconfig::cargo_test_run_state::CargoTestRunState;
use crate::runconfig::profile::with_profile;

use crate::runconfig::target::BuildTarget;

/// A Cargo run configuration: a bunch of values describing a Cargo command to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoCommandConfiguration {
    pub name: String,
    pub command: String,
    pub emulate_terminal: bool,
    pub working_directory: Option<Utf8PathBuf>,
    pub channel: RustChannel,
    pub required_features: bool,
    pub all_features: bool,
    pub with_sudo: bool,
    pub build_target: BuildTarget,
    pub backtrace: BacktraceMode,
    pub env: EnvironmentVariablesData,
    pub remote_target: Option<String>,
    /// The Cargo profile selected for the command, passed as `--profile` to the built-in
    /// commands supporting it.
    pub profile: Option<String>,
    is_redirect_input: bool,
    redirect_input_path: Option<String>,
}

impl CargoCommandConfiguration {
    /// A configuration running `cargo run` in the directory of the first Cargo project.
    pub fn new(db: &RoverDb, name: impl Into<String>) -> CargoCommandConfiguration {
        CargoCommandConfiguration {
            name: name.into(),
            command: "run".to_owned(),
            emulate_terminal: CargoCommandConfiguration::emulate_terminal_default(),
            working_directory: db.cargo_projects().and_then(|it| {
                it.all_projects()
                    .first()
                    .map(|it| it.working_directory().to_owned())
            }),
            channel: RustChannel::Default,
            required_features: true,
            all_features: false,
            with_sudo: false,
            build_target: BuildTarget::Remote,
            backtrace: BacktraceMode::Short,
            env: EnvironmentVariablesData::default(),
            remote_target: None,
            profile: None,
            is_redirect_input: false,
            redirect_input_path: None,
        }
    }

    pub fn emulate_terminal_default() -> bool {
        is_feature_enabled(RsExperiments::EMULATE_TERMINAL) && !is_unit_test_mode()
    }

    pub fn suggested_name(&self) -> String {
        self.command
            .split(' ')
            .next()
            .unwrap_or_default()
            .capitalized()
    }

    pub fn is_redirect_input(&self) -> bool {
        self.is_redirect_input
    }

    pub fn set_redirect_input(&mut self, value: bool) {
        self.is_redirect_input = value;
    }

    pub fn redirect_input_path(&self) -> Option<&str> {
        self.redirect_input_path.as_deref()
    }

    pub fn set_redirect_input_path(&mut self, value: Option<String>) {
        self.redirect_input_path = value;
    }

    /// The file the input is redirected from, if the redirection is enabled and the path is set.
    /// A relative path is resolved against the working directory.
    pub fn redirect_input_file(&self, _db: &RoverDb) -> Option<Utf8PathBuf> {
        if !self.is_redirect_input {
            return None;
        }
        let path = self
            .redirect_input_path
            .as_deref()
            .filter(|it| !it.is_empty())?;
        let path = Utf8PathBuf::from(to_system_dependent_name(path));
        match &self.working_directory {
            Some(working_directory) if !path.is_absolute() => Some(working_directory.join(path)),
            _ => Some(path),
        }
    }

    pub fn default_target_name(&self) -> Option<&str> {
        self.remote_target.as_deref()
    }

    pub fn set_default_target_name(&mut self, target_name: Option<String>) {
        self.remote_target = target_name;
    }

    pub fn has_remote_target(&self) -> bool {
        self.default_target_name().is_some()
    }

    pub fn set_from_cmd(&mut self, cmd: &CargoCommandLine) {
        self.channel = cmd.channel;
        self.command = to_raw_command(cmd);
        self.required_features = cmd.required_features;
        self.all_features = cmd.all_features;
        self.emulate_terminal = cmd.emulate_terminal;
        self.with_sudo = cmd.with_sudo;
        self.backtrace = cmd.backtrace_mode;
        self.working_directory = Some(cmd.working_directory.clone());
        self.env = cmd.environment_variables.clone();
        self.is_redirect_input = cmd.redirect_input_from.is_some();
        self.redirect_input_path = cmd
            .redirect_input_from
            .as_ref()
            .map(|it| it.as_str().to_owned());
    }

    pub fn can_be_from(&self, cmd: &CargoCommandLine) -> bool {
        self.command == to_raw_command(cmd)
    }

    pub fn check_configuration(&self, db: &RoverDb) -> Result<(), RuntimeConfigurationException> {
        if self.is_redirect_input {
            let file = self.redirect_input_file(db);
            match file {
                Some(file) if file.exists() => {
                    if !file.is_file() {
                        return Err(RuntimeConfigurationWarning {
                            message: RsBundle::message("dialog.message.input.file.not.valid", &[]),
                        }
                        .into());
                    }
                }
                _ => {
                    return Err(RuntimeConfigurationWarning {
                        message: RsBundle::message("dialog.message.input.file.doesn.t.exist", &[]),
                    }
                    .into());
                }
            }
        }

        let config = match self.clean(db) {
            CleanConfiguration::Ok(config) => config,
            CleanConfiguration::Err(error) => return Err(error.into()),
        };

        // TODO: remove when `ElevationService` supports error stream redirection
        // https://github.com/intellij-rust/intellij-rust/issues/7320
        if self.with_sudo && self.show_test_tool_window(db, &config.cmd) {
            let key = if cfg!(windows) {
                "notification.run.tests.as.root.windows"
            } else {
                "notification.run.tests.as.root.unix"
            };
            return Err(RuntimeConfigurationWarning {
                message: RsBundle::message(key, &[]),
            }
            .into());
        }
        Ok(())
    }

    pub(crate) fn show_test_tool_window(
        &self,
        _db: &RoverDb,
        command_line: &CargoCommandLine,
    ) -> bool {
        if !CargoTestRunState::is_test_tool_window_enabled() {
            false
        } else if !matches!(command_line.command.as_str(), "test" | "bench") {
            false
        } else if command_line
            .additional_arguments
            .iter()
            .any(|it| it == "--nocapture")
        {
            false
        } else if TEST_NOCAPTURE_ENABLED.load(Ordering::Relaxed) {
            false
        } else {
            !self.has_remote_target()
        }
    }

    pub fn clean(&self, db: &RoverDb) -> CleanConfiguration {
        let Some(working_directory) = self.working_directory.clone() else {
            return CleanConfiguration::error(RsBundle::message(
                "dialog.message.no.working.directory.specified",
                &[],
            ));
        };

        let Some(parsed) = ParsedCommand::parse(&self.command) else {
            return CleanConfiguration::error(RsBundle::message(
                "dialog.message.no.command.specified",
                &[],
            ));
        };
        let mut cmd = CargoCommandLine {
            command: parsed.command,
            working_directory,
            additional_arguments: parsed.additional_arguments,
            redirect_input_from: self.redirect_input_file(db),
            emulate_terminal: self.emulate_terminal,
            backtrace_mode: self.backtrace,
            toolchain: parsed.toolchain,
            channel: self.channel,
            environment_variables: self.env.clone(),
            required_features: self.required_features,
            all_features: self.all_features,
            with_sudo: self.with_sudo,
        };
        if let Some(profile) = &self.profile {
            cmd = with_profile(cmd, profile);
        }

        let Some(toolchain) = db
            .try_service::<RustProjectSettingsService>()
            .and_then(|settings| toolchain(&settings))
        else {
            return CleanConfiguration::error(RsBundle::message(
                "dialog.message.no.rust.toolchain.specified",
                &[],
            ));
        };

        if !toolchain.looks_like_valid_toolchain() {
            return CleanConfiguration::error(RsBundle::message(
                "dialog.message.invalid.toolchain",
                &[&toolchain.presentable_location()],
            ));
        }

        if !toolchain.is_rustup_available() && self.channel != RustChannel::Default {
            let channel = self.channel.channel().unwrap_or("[default]");
            return CleanConfiguration::error(RsBundle::message(
                "dialog.message.channel.set.explicitly.with.no.rustup.available",
                &[&channel],
            ));
        }

        CleanConfiguration::Ok(CleanConfigurationOk { cmd, toolchain })
    }

    /// The arguments of `cargo` the configuration runs: the toolchain override, the command
    /// and its arguments, with the selected profile applied.
    pub fn cargo_arguments(&self) -> Option<Vec<String>> {
        let parsed = ParsedCommand::parse(&self.command)?;
        let mut cmd = CargoCommandLine::with_arguments(
            parsed.command,
            Utf8PathBuf::new(),
            parsed.additional_arguments,
        );
        if let Some(profile) = &self.profile {
            cmd = with_profile(cmd, profile);
        }
        Some(
            parsed
                .toolchain
                .map(|it| format!("+{it}"))
                .into_iter()
                .chain(std::iter::once(cmd.command))
                .chain(cmd.additional_arguments)
                .collect(),
        )
    }

    pub fn find_cargo_project_list(
        db: &RoverDb,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<Arc<CargoProject>> {
        let cargo_projects = db.cargo_projects()?;
        if let [single] = cargo_projects.all_projects().as_slice() {
            return Some(single.clone());
        }

        let manifest_path = additional_args
            .iter()
            .position(|it| it == "--manifest-path")
            .and_then(|index| additional_args.get(index + 1))
            .map(Utf8Path::new);

        manifest_path
            .and_then(Utf8Path::parent)
            .into_iter()
            .chain(working_directory)
            .find_map(|dir| cargo_projects.find_project_for_file(&VfsPath::new_local(dir)))
    }

    pub fn find_cargo_project_string(
        db: &RoverDb,
        cmd: &str,
        working_directory: Option<&Utf8Path>,
    ) -> Option<Arc<CargoProject>> {
        CargoCommandConfiguration::find_cargo_project_list(
            db,
            &ParametersListUtil::parse(cmd),
            working_directory,
        )
    }

    pub fn find_cargo_package(
        cargo_project: &CargoProject,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<Package> {
        find_cargo_package(
            cargo_project.workspace(),
            additional_args,
            working_directory,
        )
    }

    pub fn find_cargo_targets(cargo_package: &Package, additional_args: &[String]) -> Vec<Target> {
        find_cargo_targets(cargo_package, additional_args)
    }
}

fn to_raw_command(cmd: &CargoCommandLine) -> String {
    let toolchain_override = cmd.toolchain.as_ref().map(|it| format!("+{it}"));
    toolchain_override
        .iter()
        .chain(std::iter::once(&cmd.command))
        .chain(&cmd.additional_arguments)
        .map(|it| escape_parameter(it))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Escapes a single argument so that [`ParametersListUtil::parse`] reads it back.
pub(crate) fn escape_parameter(argument: &str) -> String {
    let mut escaped = argument.replace('"', "\\\"");
    if escaped.is_empty() || escaped.contains(char::is_whitespace) || escaped.contains('|') {
        // Don't let a trailing backslash unintentionally escape the closing quote.
        let trailing_backslashes = escaped.len() - escaped.trim_end_matches('\\').len();
        escaped = format!("\"{escaped}\"");
        escaped.push_str(&"\\".repeat(trailing_backslashes));
    }
    escaped
}

fn to_system_dependent_name(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.to_owned()
    }
}

/// An invalid configuration that cannot be run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct RuntimeConfigurationError {
    pub message: String,
}

/// A configuration that can be run but is likely to misbehave.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct RuntimeConfigurationWarning {
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuntimeConfigurationException {
    #[error(transparent)]
    Error(#[from] RuntimeConfigurationError),
    #[error(transparent)]
    Warning(#[from] RuntimeConfigurationWarning),
}

/// The result of validating a [`CargoCommandConfiguration`].
#[derive(Debug, Clone)]
pub enum CleanConfiguration {
    Ok(CleanConfigurationOk),
    Err(RuntimeConfigurationError),
}

#[derive(Debug, Clone)]
pub struct CleanConfigurationOk {
    pub cmd: CargoCommandLine,
    pub toolchain: Arc<dyn RsToolchainBase>,
}

impl CleanConfiguration {
    pub fn error(message: impl Into<String>) -> CleanConfiguration {
        CleanConfiguration::Err(RuntimeConfigurationError {
            message: message.into(),
        })
    }

    pub fn ok(&self) -> Option<&CleanConfigurationOk> {
        match self {
            CleanConfiguration::Ok(ok) => Some(ok),
            CleanConfiguration::Err(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParsedCommand {
    pub command: String,
    pub toolchain: Option<String>,
    pub additional_arguments: Vec<String>,
}

impl ParsedCommand {
    pub fn parse(raw_command: &str) -> Option<ParsedCommand> {
        let args = ParametersListUtil::parse(raw_command);
        let command_index = args.iter().position(|it| !it.starts_with('+'))?;
        let toolchain = args
            .first()
            .and_then(|it| it.strip_prefix('+'))
            .map(str::to_owned);
        Some(ParsedCommand {
            command: args[command_index].clone(),
            toolchain,
            additional_arguments: args[command_index + 1..].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_command_round_trips() {
        let mut cmd = CargoCommandLine::with_arguments(
            "test",
            "/project",
            vec!["--name".to_owned(), "a b".to_owned(), String::new()],
        );
        cmd.toolchain = Some("nightly".to_owned());
        let raw = to_raw_command(&cmd);
        assert_eq!(raw, "+nightly test --name \"a b\" \"\"");
        let parsed = ParsedCommand::parse(&raw).unwrap();
        assert_eq!(parsed.toolchain.as_deref(), Some("nightly"));
        assert_eq!(parsed.command, "test");
        assert_eq!(parsed.additional_arguments, ["--name", "a b", ""]);
    }

    #[test]
    fn escapes_quotes() {
        assert_eq!(escape_parameter("a\"b"), "a\\\"b");
        assert_eq!(escape_parameter("a|b"), "\"a|b\"");
    }
}
