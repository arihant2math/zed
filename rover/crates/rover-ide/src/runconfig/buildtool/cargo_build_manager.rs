//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/buildtool/CargoBuildManager.kt

use rover_cargo::toolchain::CargoCommandLine;
use rover_cargo::util::CargoArgsParser;
use rover_db::RoverDb;

use crate::runconfig::cargo_test_run_state::test_environment;
use crate::runconfig::command::cargo_command_configuration::escape_parameter;
use crate::runconfig::command::{CargoCommandConfiguration, CleanConfiguration, ParsedCommand};
use crate::runconfig::target::{TargetEnvironmentConfiguration, UtilsCargoCommandConfigurationExt};

const BUILDABLE_COMMANDS: [&str; 3] = ["run", "test", "bench"];

/// Whether `configuration` only builds: `cargo build`, `cargo check`, `cargo clippy` or
/// `cargo test --no-run`.
pub fn is_build_configuration(configuration: &CargoCommandConfiguration) -> bool {
    let Some(parsed) = ParsedCommand::parse(&configuration.command) else {
        return false;
    };
    match parsed.command.as_str() {
        "build" | "check" | "clippy" => true,
        "test" | "bench" => {
            CargoArgsParser::parse_args(&parsed.command, &parsed.additional_arguments)
                .command_arguments
                .iter()
                .any(|it| it == "--no-run")
        }
        _ => false,
    }
}

/// The configuration building what `configuration` runs, before it runs.
///
/// The build uses the Cargo options, the profile and the environment of the run, including the
/// `RUSTC_BOOTSTRAP` the test console adds, so that the run finds everything compiled instead of
/// compiling it a second time.
pub fn get_build_configuration(
    db: &RoverDb,
    configuration: &CargoCommandConfiguration,
    targets: &[TargetEnvironmentConfiguration],
) -> Option<CargoCommandConfiguration> {
    if is_build_configuration(configuration) {
        return Some(configuration.clone());
    }
    let parsed = ParsedCommand::parse(&configuration.command)?;
    if !BUILDABLE_COMMANDS.contains(&parsed.command.as_str()) {
        return None;
    }
    let mut command_arguments =
        CargoArgsParser::parse_args(&parsed.command, &parsed.additional_arguments)
            .command_arguments;
    command_arguments.extend(configuration.local_build_args_for_remote_run(targets));

    // https://github.com/intellij-rust/intellij-rust/issues/3707
    if parsed.command == "test" && command_arguments.iter().any(|it| it == "--doc") {
        return None;
    }

    let build_command: &[&str] = match parsed.command.as_str() {
        "run" => &["build"],
        "test" => &["test", "--no-run"],
        "bench" => &["bench", "--no-run"],
        _ => return None,
    };
    let toolchain = parsed.toolchain.as_ref().map(|it| format!("+{it}"));
    let mut build_configuration = configuration.clone();
    build_configuration.name = format!("Build `{}`", build_configuration.name);
    build_configuration.command = toolchain
        .iter()
        .map(String::as_str)
        .chain(build_command.iter().copied())
        .chain(command_arguments.iter().map(String::as_str))
        .map(escape_parameter)
        .collect::<Vec<_>>()
        .join(" ");
    build_configuration.emulate_terminal = false;
    // Building requires neither root privileges nor input.
    build_configuration.with_sudo = false;
    build_configuration.set_redirect_input(false);
    if !build_configuration.build_target.is_remote() {
        build_configuration.set_default_target_name(None);
    }
    if let Some(run) = run_command_line(db, configuration) {
        build_configuration.env = run.environment_variables;
    }
    Some(build_configuration)
}

/// The command line of a test run of `configuration` with the environment the test console
/// runs it with, `None` if it doesn't run in the test console.
fn run_command_line(
    db: &RoverDb,
    configuration: &CargoCommandConfiguration,
) -> Option<CargoCommandLine> {
    let cmd = match configuration.clean(db) {
        CleanConfiguration::Ok(it) => it.cmd,
        CleanConfiguration::Err(_) => return None,
    };
    if !configuration.show_test_tool_window(db, &cmd) {
        return None;
    }
    let rustc_version = CargoCommandConfiguration::find_cargo_project_list(
        db,
        &cmd.additional_arguments,
        Some(&cmd.working_directory),
    )
    .and_then(|project| project.rustc_info()?.version.clone());
    let environment_variables = test_environment(rustc_version.as_ref(), &cmd);
    Some(CargoCommandLine {
        environment_variables,
        ..cmd
    })
}
