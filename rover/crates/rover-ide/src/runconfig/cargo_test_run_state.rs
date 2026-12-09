//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/CargoTestRunState.kt

use std::process::Command;
use std::sync::{Arc, LazyLock};

use camino::Utf8Path;
use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_base::notifications::{Notification, NotificationSeverity, NotificationSink};
use rover_base::user_data::UserDataMap;
use rover_cargo::project::model::CargoProject;
use rover_cargo::toolchain::impl_::RustcVersion;
use rover_cargo::toolchain::tools::{Cargo, CargoExt, CargoProjectContext, RustcExt};
use rover_cargo::toolchain::{
    CargoCommandLine, EnvironmentVariablesData, RUSTC_BOOTSTRAP, RsToolchainBase, RustChannel,
};
use rover_cargo::util::{
    BuildToolUtilsUserDataExt, CargoPatch, ToolchainUtilStrExt, apply_cargo_patches,
};
use rover_db::RoverDb;
use rustc_hash::FxHashMap;
use semver::Version;

use crate::runconfig::command::CargoCommandConfiguration;
use crate::runconfig::utils::add_format_json_option;

/// Stable Rust test framework does not support `-Z unstable-options --format json` since
/// 1.70.0-beta (<https://github.com/rust-lang/rust/pull/109044>).
static RUSTC_1_70_BETA: LazyLock<Version> = LazyLock::new(|| "1.70.0-beta".parse_semver());

const DO_NOT_SHOW_KEY: &str = "org.rust.cargo.test.rustc.bootstrap.do.not.show";

const TEST_TOOL_WINDOW_SETTING_KEY: &str = "org.rust.cargo.test.tool.window";

const CHANGES_URL: &str =
    "https://blog.rust-lang.org/2023/06/01/Rust-1.70.0.html#enforced-stability-in-the-test-cli";

const ACTION_CHANGES: &str = "changes";
const ACTION_DISABLE: &str = "disable";
const ACTION_REVERT: &str = "revert";

/// Application-wide boolean settings, the equivalent of `PropertiesComponent` and
/// `AdvancedSettings`.
static BOOLEAN_PROPERTIES: LazyLock<Mutex<FxHashMap<&'static str, bool>>> =
    LazyLock::new(|| Mutex::new(FxHashMap::default()));

fn boolean_property(key: &'static str, default: bool) -> bool {
    BOOLEAN_PROPERTIES
        .lock()
        .get(key)
        .copied()
        .unwrap_or(default)
}

fn set_boolean_property(key: &'static str, value: bool) {
    BOOLEAN_PROPERTIES.lock().insert(key, value);
}

/// The state of running `cargo test` for a run configuration. The test run is reported through
/// libtest's JSON format, so the command line is patched accordingly.
pub struct CargoTestRunState {
    pub run_configuration: CargoCommandConfiguration,
    pub toolchain: Arc<dyn RsToolchainBase>,
    pub command_line: CargoCommandLine,
    pub cargo_project: Option<Arc<CargoProject>>,
    command_line_patches: Vec<CargoPatch>,
}

impl CargoTestRunState {
    /// `environment` holds the patches registered for the execution.
    pub fn new(
        db: &RoverDb,
        notifications: Arc<dyn NotificationSink>,
        environment: &UserDataMap,
        run_configuration: CargoCommandConfiguration,
        command_line: CargoCommandLine,
        toolchain: Arc<dyn RsToolchainBase>,
    ) -> CargoTestRunState {
        let cargo_project = CargoCommandConfiguration::find_cargo_project_list(
            db,
            &command_line.additional_arguments,
            Some(command_line.working_directory.as_path()),
        );
        let mut command_line_patches = environment.cargo_patches();
        command_line_patches.push(CargoTestRunState::cargo_test_patch(
            cargo_project.clone(),
            notifications,
        ));
        CargoTestRunState {
            run_configuration,
            toolchain,
            command_line,
            cargo_project,
            command_line_patches,
        }
    }

    fn cargo_test_patch(
        cargo_project: Option<Arc<CargoProject>>,
        notifications: Arc<dyn NotificationSink>,
    ) -> CargoPatch {
        Arc::new(move |command_line: CargoCommandLine| {
            let rustc_version = cargo_project
                .as_ref()
                .and_then(|it| it.rustc_info())
                .and_then(|it| it.version.as_ref());
            let requires_rustc_bootstrap = !rustc_version.is_some_and(|version| {
                version.channel == RustChannel::Nightly
                    || version.channel == RustChannel::Dev
                    || version.semver < *RUSTC_1_70_BETA
            });
            let environment_variables = if requires_rustc_bootstrap {
                if !boolean_property(DO_NOT_SHOW_KEY, false) {
                    show_rustc_bootstrap_warning(&*notifications);
                }
                let old_variables = &command_line.environment_variables;
                let mut envs = old_variables.envs.clone();
                envs.insert(RUSTC_BOOTSTRAP.to_owned(), "1".to_owned());
                EnvironmentVariablesData::create(envs, old_variables.is_pass_parent_envs)
            } else {
                command_line.environment_variables.clone()
            };

            // TODO: always pass `with_sudo` when `com.intellij.execution.process.ElevationService`
            // supports error stream redirection
            // https://github.com/intellij-rust/intellij-rust/issues/7320
            if command_line.with_sudo {
                let message = if cfg!(windows) {
                    RsBundle::message("notification.run.tests.as.root.windows", &[])
                } else {
                    RsBundle::message("notification.run.tests.as.root.unix", &[])
                };
                notifications.notify(Notification::new(
                    "",
                    message,
                    NotificationSeverity::Warning,
                ));
            }

            CargoCommandLine {
                additional_arguments: CargoTestRunState::patch_args(&command_line),
                environment_variables,
                emulate_terminal: false,
                with_sudo: false,
                ..command_line
            }
        })
    }

    fn working_directory(&self) -> Option<&Utf8Path> {
        self.cargo_project.as_ref().map(|it| it.working_directory())
    }

    pub fn cargo(&self) -> Cargo {
        self.toolchain.cargo_or_wrapper(self.working_directory())
    }

    pub fn rust_version(&self) -> Option<RustcVersion> {
        self.toolchain
            .rustc()
            .query_version(self.working_directory())
    }

    pub fn prepare_command_line(&self, additional_patches: &[CargoPatch]) -> CargoCommandLine {
        let command_line =
            apply_cargo_patches(self.command_line.clone(), &self.command_line_patches);
        apply_cargo_patches(command_line, additional_patches)
    }

    /// The process to run for this state: the patched command line as a colored `cargo` call.
    pub fn to_command(&self, context: &dyn CargoProjectContext) -> Command {
        self.cargo()
            .to_colored_command_line(context, &self.prepare_command_line(&[]))
    }

    /// Handles the action `action_id` chosen in a notification shown by this state.
    pub fn handle_notification_action(notifications: &dyn NotificationSink, action_id: &str) {
        match action_id {
            ACTION_DISABLE => {
                set_boolean_property(TEST_TOOL_WINDOW_SETTING_KEY, false);
                show_confirmation_info(notifications);
            }
            ACTION_REVERT => set_boolean_property(TEST_TOOL_WINDOW_SETTING_KEY, true),
            _ => {}
        }
    }

    /// Whether the Test tool window shows the results of `cargo test`.
    pub fn is_test_tool_window_enabled() -> bool {
        boolean_property(TEST_TOOL_WINDOW_SETTING_KEY, true)
    }

    /// The URL opened by the `changes` action of the rustc bootstrap warning.
    pub const fn changes_url() -> &'static str {
        CHANGES_URL
    }

    pub fn patch_args(command_line: &CargoCommandLine) -> Vec<String> {
        let (mut pre, mut post) = command_line.split_on_double_dash();

        let no_fail_fast_option = "--no-fail-fast";
        if !pre.iter().any(|it| it == no_fail_fast_option) {
            pre.push(no_fail_fast_option.to_owned());
        }

        let unstable_option = "-Z";
        if !post.iter().any(|it| it == unstable_option) {
            post.push(unstable_option.to_owned());
            post.push("unstable-options".to_owned());
        }

        add_format_json_option(&mut post, "--format", "json");
        post.push("--show-output".to_owned());

        if post.is_empty() {
            pre
        } else {
            pre.push("--".to_owned());
            pre.extend(post);
            pre
        }
    }
}

fn show_rustc_bootstrap_warning(notifications: &dyn NotificationSink) {
    let rustc_bootstrap = format!("{RUSTC_BOOTSTRAP}=1");
    let line_break = "<br>".to_owned();
    let content = RsBundle::message(
        "rustc.bootstrap.warning",
        &[
            &html_link(
                ACTION_CHANGES,
                &RsBundle::message("rust.1.70.0.stable", &[]),
            ),
            &html_bold(&RsBundle::message("cargo.test", &[])),
            &html_bold(&rustc_bootstrap),
            &line_break,
            &html_link(
                ACTION_DISABLE,
                &RsBundle::message("disabling.the.test.tool.window", &[]),
            ),
        ],
    );
    notifications.notify(
        Notification::new(
            RsBundle::message(
                "notification.title.potentially.inconsistent.build.test.results",
                &[],
            ),
            content,
            NotificationSeverity::Warning,
        )
        .with_action(ACTION_CHANGES, RsBundle::message("rust.1.70.0.stable", &[]))
        .with_action(
            ACTION_DISABLE,
            RsBundle::message("disabling.the.test.tool.window", &[]),
        ),
    );

    set_boolean_property(DO_NOT_SHOW_KEY, true);
}

fn show_confirmation_info(notifications: &dyn NotificationSink) {
    let line_break = "<br>".to_owned();
    let content = RsBundle::message(
        "the.0.tool.window.was.disabled.1.2",
        &[
            &html_bold(&RsBundle::message("test", &[])),
            &line_break,
            &html_link(ACTION_REVERT, &RsBundle::message("revert", &[])),
        ],
    );
    notifications.notify(
        Notification::new("", content, NotificationSeverity::Information)
            .with_action(ACTION_REVERT, RsBundle::message("revert", &[])),
    );
}

fn html_link(target: &str, text: &str) -> String {
    format!("<a href=\"{target}\">{text}</a>")
}

fn html_bold(text: &str) -> String {
    format!("<b>{text}</b>")
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;

    use super::*;

    fn patch_args(arguments: &[&str]) -> Vec<String> {
        let command_line = CargoCommandLine::with_arguments(
            "test",
            Utf8PathBuf::from("/project"),
            arguments.iter().map(|it| (*it).to_owned()).collect(),
        );
        CargoTestRunState::patch_args(&command_line)
    }

    #[test]
    fn patch_args_adds_test_options() {
        assert_eq!(
            patch_args(&[]),
            [
                "--no-fail-fast",
                "--",
                "--format=json",
                "-Z",
                "unstable-options",
                "--show-output"
            ]
        );
    }

    #[test]
    fn patch_args_keeps_user_options() {
        assert_eq!(
            patch_args(&["--no-fail-fast", "foo", "--", "-Z", "x", "--nocapture"]),
            [
                "--no-fail-fast",
                "foo",
                "--",
                "--format=json",
                "-Z",
                "x",
                "--nocapture",
                "--show-output"
            ]
        );
    }
}
