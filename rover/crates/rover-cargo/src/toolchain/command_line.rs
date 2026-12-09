//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/CommandLine.kt

use std::process::Command;

use camino::{Utf8Path, Utf8PathBuf};
use indexmap::IndexMap;
use rover_base::experiments::RsExperiments;
use rover_base::openapiext::{is_feature_enabled, is_unit_test_mode};

use crate::project::workspace::{Package, Target, TargetKind};
use crate::util::split_on_double_dash;

use super::{BacktraceMode, RustChannel};

/// User-defined environment variables of a command, mirroring IntelliJ's
/// `EnvironmentVariablesData`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentVariablesData {
    pub envs: IndexMap<String, String>,
    pub is_pass_parent_envs: bool,
}

impl EnvironmentVariablesData {
    pub fn create(
        envs: IndexMap<String, String>,
        is_pass_parent_envs: bool,
    ) -> EnvironmentVariablesData {
        EnvironmentVariablesData {
            envs,
            is_pass_parent_envs,
        }
    }

    /// Adds the variables to `command`. If `consider_parent_envs` is set and the parent
    /// environment must not be passed, the environment of `command` is cleared first, so this
    /// must be called before any other environment changes.
    pub fn configure_command_line(&self, command: &mut Command, consider_parent_envs: bool) {
        if consider_parent_envs && !self.is_pass_parent_envs {
            command.env_clear();
        }
        command.envs(&self.envs);
    }
}

impl Default for EnvironmentVariablesData {
    fn default() -> EnvironmentVariablesData {
        EnvironmentVariablesData::create(IndexMap::new(), true)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoCommandLine {
    /// Can't be an enum because of custom subcommands.
    pub command: String,
    /// Note that the working directory selects the Cargo project as well.
    pub working_directory: Utf8PathBuf,
    pub additional_arguments: Vec<String>,
    pub redirect_input_from: Option<Utf8PathBuf>,
    /// Whether the command should be run in a terminal emulator.
    pub emulate_terminal: bool,
    pub backtrace_mode: BacktraceMode,
    pub toolchain: Option<String>,
    pub channel: RustChannel,
    pub environment_variables: EnvironmentVariablesData,
    pub required_features: bool,
    pub all_features: bool,
    pub with_sudo: bool,
}

impl CargoCommandLine {
    pub fn new(
        command: impl Into<String>,
        working_directory: impl Into<Utf8PathBuf>,
    ) -> CargoCommandLine {
        CargoCommandLine {
            command: command.into(),
            working_directory: working_directory.into(),
            additional_arguments: Vec::new(),
            redirect_input_from: None,
            emulate_terminal: emulate_terminal_default(),
            backtrace_mode: BacktraceMode::DEFAULT,
            toolchain: None,
            channel: RustChannel::Default,
            environment_variables: EnvironmentVariablesData::default(),
            required_features: true,
            all_features: false,
            with_sudo: false,
        }
    }

    pub fn with_arguments(
        command: impl Into<String>,
        working_directory: impl Into<Utf8PathBuf>,
        additional_arguments: Vec<String>,
    ) -> CargoCommandLine {
        CargoCommandLine {
            additional_arguments,
            ..CargoCommandLine::new(command, working_directory)
        }
    }

    pub fn executable_name(&self) -> &'static str {
        "cargo"
    }

    /// Adds `arg` to [`CargoCommandLine::additional_arguments`] as a positional argument, in
    /// other words, inserts `arg` right after the `--` argument.
    pub fn with_positional_argument(self, arg: &str) -> CargoCommandLine {
        let (pre, post) = self.split_on_double_dash();
        if post.iter().any(|it| it == arg) {
            return self;
        }
        let additional_arguments = pre
            .into_iter()
            .chain(["--".to_owned(), arg.to_owned()])
            .chain(post)
            .collect();
        CargoCommandLine {
            additional_arguments,
            ..self
        }
    }

    /// Splits [`CargoCommandLine::additional_arguments`] into the parts before and after `--`.
    /// For `cargo run --release -- foo bar`, returns `(["--release"], ["foo", "bar"])`.
    pub fn split_on_double_dash(&self) -> (Vec<String>, Vec<String>) {
        split_on_double_dash(&self.additional_arguments)
    }

    pub fn prepend_argument(mut self, arg: &str) -> CargoCommandLine {
        self.additional_arguments.insert(0, arg.to_owned());
        self
    }

    /// A command for `targets`, which must all belong to the same package.
    pub fn for_targets(
        targets: &[Target],
        command: &str,
        additional_arguments: Vec<String>,
        channel: RustChannel,
        environment_variables: EnvironmentVariablesData,
        use_package_option: bool,
        is_doctest: bool,
    ) -> CargoCommandLine {
        let pkg = targets
            .first()
            .expect("invariant: command lines are created for at least one target")
            .pkg();
        // Make sure the selection does not span more than one package.
        debug_assert!(
            targets
                .iter()
                .all(|it| it.pkg().root_directory() == pkg.root_directory())
        );

        let mut seen_names = Vec::new();
        let mut target_args = Vec::new();
        for target in targets {
            if seen_names.contains(&target.name()) {
                continue;
            }
            seen_names.push(target.name());
            let option = match target.kind() {
                TargetKind::Bin => Some("--bin"),
                TargetKind::Test => Some("--test"),
                TargetKind::ExampleBin | TargetKind::ExampleLib(_) => Some("--example"),
                TargetKind::Bench => Some("--bench"),
                TargetKind::Lib(_) => {
                    target_args.push(if is_doctest { "--doc" } else { "--lib" }.to_owned());
                    None
                }
                TargetKind::CustomBuild | TargetKind::Unknown => None,
            };
            if let Some(option) = option {
                target_args.push(option.to_owned());
                target_args.push(target.name().to_owned());
            }
        }

        let working_directory = if use_package_option {
            pkg.workspace().content_root().to_owned()
        } else {
            pkg.root_directory()
        };

        let mut command_line_arguments = Vec::new();
        if use_package_option {
            command_line_arguments.push("--package".to_owned());
            command_line_arguments.push(pkg.name().to_owned());
        }
        command_line_arguments.extend(target_args);
        command_line_arguments.extend(additional_arguments);

        CargoCommandLine {
            channel,
            environment_variables,
            ..CargoCommandLine::with_arguments(command, working_directory, command_line_arguments)
        }
    }

    pub fn for_target(
        target: &Target,
        command: &str,
        additional_arguments: Vec<String>,
        channel: RustChannel,
        environment_variables: EnvironmentVariablesData,
        use_package_option: bool,
    ) -> CargoCommandLine {
        CargoCommandLine::for_targets(
            std::slice::from_ref(target),
            command,
            additional_arguments,
            channel,
            environment_variables,
            use_package_option,
            false,
        )
    }

    /// A command for the Cargo project with the working directory `working_directory`.
    pub fn for_project(
        working_directory: &Utf8Path,
        command: &str,
        additional_arguments: Vec<String>,
        emulate_terminal: bool,
        toolchain: Option<String>,
        channel: RustChannel,
        environment_variables: EnvironmentVariablesData,
    ) -> CargoCommandLine {
        CargoCommandLine {
            emulate_terminal,
            toolchain,
            channel,
            environment_variables,
            ..CargoCommandLine::with_arguments(command, working_directory, additional_arguments)
        }
    }

    pub fn for_package(
        cargo_package: &Package,
        command: &str,
        additional_arguments: Vec<String>,
    ) -> CargoCommandLine {
        let mut arguments = vec!["--package".to_owned(), cargo_package.name().to_owned()];
        arguments.extend(additional_arguments);
        CargoCommandLine::with_arguments(
            command,
            cargo_package.workspace().content_root(),
            arguments,
        )
    }
}

pub(crate) fn emulate_terminal_default() -> bool {
    is_feature_enabled(RsExperiments::EMULATE_TERMINAL) && !is_unit_test_mode()
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;

    use super::*;
    use crate::cargo::{CargoConfig, CfgOptions};
    use crate::project::workspace::cargo_workspace::tests::{lib, package, target};
    use crate::project::workspace::{CargoWorkspace, CargoWorkspaceData, PackageOrigin};

    fn args(args: &[&str]) -> Vec<String> {
        args.iter().map(|it| it.to_string()).collect()
    }

    fn command_line(arguments: &[&str]) -> CargoCommandLine {
        CargoCommandLine::with_arguments("run", "/my-crate", args(arguments))
    }

    #[test]
    fn executable_arguments() {
        assert!(
            command_line(&["--bin", "someproj"])
                .split_on_double_dash()
                .1
                .is_empty()
        );
        assert!(
            command_line(&["--bin", "someproj", "--"])
                .split_on_double_dash()
                .1
                .is_empty()
        );
        assert_eq!(
            command_line(&["--bin", "someproj", "--", "arg1"])
                .split_on_double_dash()
                .1,
            ["arg1"]
        );
    }

    #[test]
    fn subcommand_arguments() {
        for arguments in [
            &["--bin", "someproj"][..],
            &["--bin", "someproj", "--"],
            &["--bin", "someproj", "--", "arg1"],
        ] {
            assert_eq!(
                command_line(arguments).split_on_double_dash().0,
                ["--bin", "someproj"]
            );
        }
    }

    #[test]
    fn positional_argument() {
        let command = command_line(&["--release", "--", "a"]);
        assert_eq!(
            command
                .clone()
                .with_positional_argument("b")
                .additional_arguments,
            ["--release", "--", "b", "a"]
        );
        assert_eq!(command.clone().with_positional_argument("a"), command);
        assert_eq!(
            command_line(&["--release"])
                .with_positional_argument("--nocapture")
                .additional_arguments,
            ["--release", "--", "--nocapture"]
        );
        assert_eq!(
            command
                .prepend_argument("--color=always")
                .additional_arguments,
            ["--color=always", "--release", "--", "a"]
        );
    }

    fn workspace() -> CargoWorkspace {
        let targets = vec![
            lib("foo", "foo"),
            target("foo", "main", TargetKind::Bin),
            target("foo", "it", TargetKind::Test),
            target("foo", "ex", TargetKind::ExampleBin),
            target("foo", "bench", TargetKind::Bench),
            target("foo", "build", TargetKind::CustomBuild),
        ];
        let data = CargoWorkspaceData {
            packages: vec![package("foo", PackageOrigin::Workspace, targets, &[])],
            ..CargoWorkspaceData::default()
        };
        CargoWorkspace::deserialize(
            Utf8PathBuf::from("/ws/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        )
    }

    #[test]
    fn for_targets() {
        let workspace = workspace();
        let pkg = workspace.packages().next().unwrap();
        let targets: Vec<Target> = pkg.targets().collect();

        let command = CargoCommandLine::for_targets(
            &targets,
            "test",
            args(&["--", "--exact"]),
            RustChannel::Nightly,
            EnvironmentVariablesData::default(),
            true,
            false,
        );
        assert_eq!(command.working_directory, "/ws");
        assert_eq!(command.channel, RustChannel::Nightly);
        assert_eq!(
            command.additional_arguments,
            args(&[
                "--package",
                "foo",
                "--lib",
                "--bin",
                "main",
                "--test",
                "it",
                "--example",
                "ex",
                "--bench",
                "bench",
                "--",
                "--exact"
            ])
        );

        let doctest = CargoCommandLine::for_targets(
            &targets[..1],
            "test",
            Vec::new(),
            RustChannel::Default,
            EnvironmentVariablesData::default(),
            false,
            true,
        );
        assert_eq!(doctest.working_directory, pkg.root_directory());
        assert_eq!(doctest.additional_arguments, ["--doc"]);

        let bin = CargoCommandLine::for_target(
            &targets[1],
            "run",
            Vec::new(),
            RustChannel::Default,
            EnvironmentVariablesData::default(),
            true,
        );
        assert_eq!(
            bin.additional_arguments,
            ["--package", "foo", "--bin", "main"]
        );
    }

    #[test]
    fn for_package_and_project() {
        let workspace = workspace();
        let pkg = workspace.packages().next().unwrap();
        let command = CargoCommandLine::for_package(&pkg, "build", args(&["--release"]));
        assert_eq!(command.working_directory, "/ws");
        assert_eq!(
            command.additional_arguments,
            ["--package", "foo", "--release"]
        );
        assert!(command.required_features);

        let command = CargoCommandLine::for_project(
            Utf8Path::new("/ws"),
            "fmt",
            args(&["--all"]),
            false,
            Some("nightly-2020-01-01".to_owned()),
            RustChannel::Default,
            EnvironmentVariablesData::default(),
        );
        assert_eq!(command.toolchain.as_deref(), Some("nightly-2020-01-01"));
        assert!(!command.emulate_terminal);
    }

    #[test]
    fn environment_variables() {
        let envs = IndexMap::from([("FOO".to_owned(), "1".to_owned())]);
        let mut command = Command::new("cargo");
        command.env("BAR", "2");
        EnvironmentVariablesData::create(envs.clone(), false)
            .configure_command_line(&mut command, true);
        let configured: Vec<_> = command.get_envs().collect();
        assert_eq!(configured, [("FOO".as_ref(), Some("1".as_ref()))]);

        let mut command = Command::new("cargo");
        command.env("BAR", "2");
        EnvironmentVariablesData::create(envs, false).configure_command_line(&mut command, false);
        assert_eq!(command.get_envs().count(), 2);
    }
}
