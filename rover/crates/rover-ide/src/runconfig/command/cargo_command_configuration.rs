//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/command/CargoCommandConfiguration.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/RsCommandConfiguration.kt

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::experiments::RsExperiments;
use rover_base::openapiext::{is_feature_enabled, is_unit_test_mode};
use rover_base::stdext::UtilsStrExt;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{Package, Target};
use rover_cargo::toolchain::tools::{find_cargo_package, find_cargo_targets};
use rover_cargo::toolchain::{
    BacktraceMode, CargoCommandLine, EnvironmentVariablesData, RsToolchainBase, RustChannel,
};
use rover_cargo::util::ParametersListUtil;
use rover_db::RoverDb;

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
    pub fn redirect_input_file(&self, db: &RoverDb) -> Option<Utf8PathBuf> {
        todo!()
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
        todo!()
    }

    pub fn can_be_from(&self, cmd: &CargoCommandLine) -> bool {
        self.command == to_raw_command(cmd)
    }

    pub fn check_configuration(&self, db: &RoverDb) -> Result<(), RuntimeConfigurationException> {
        todo!()
    }

    pub(crate) fn show_test_tool_window(
        &self,
        db: &RoverDb,
        command_line: &CargoCommandLine,
    ) -> bool {
        todo!()
    }

    pub fn clean(&self, db: &RoverDb) -> CleanConfiguration {
        todo!()
    }

    pub fn find_cargo_project_list(
        db: &RoverDb,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<Arc<CargoProject>> {
        todo!()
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
    todo!()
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
