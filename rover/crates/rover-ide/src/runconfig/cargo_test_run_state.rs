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
            if requires_rustc_bootstrap(rustc_version, &command_line)
                && !boolean_property(DO_NOT_SHOW_KEY, false)
            {
                show_rustc_bootstrap_warning(&*notifications);
            }
            let environment_variables = test_environment(rustc_version, &command_line);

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

/// Whether the test harness run by `command_line` needs `RUSTC_BOOTSTRAP=1` to accept
/// `-Z unstable-options --format json`: on stable and beta toolchains since 1.70. The toolchain
/// the command line selects explicitly (`+nightly`, a channel) takes precedence over
/// `rustc_version`, the version of the toolchain of the project.
pub fn requires_rustc_bootstrap(
    rustc_version: Option<&RustcVersion>,
    command_line: &CargoCommandLine,
) -> bool {
    let explicit_channel = match command_line.channel {
        RustChannel::Default => command_line
            .toolchain
            .as_deref()
            .and_then(toolchain_channel),
        channel => Some(channel),
    };
    if let Some(channel) = explicit_channel {
        return !matches!(channel, RustChannel::Nightly | RustChannel::Dev);
    }
    if let Some(version) = command_line
        .toolchain
        .as_deref()
        .and_then(|it| semver::Version::parse(&normalize_version(it)).ok())
    {
        return version >= *RUSTC_1_70_BETA;
    }
    !rustc_version.is_some_and(|version| {
        version.channel == RustChannel::Nightly
            || version.channel == RustChannel::Dev
            || version.semver < *RUSTC_1_70_BETA
    })
}

/// The environment of the test run of `command_line`: its own variables with
/// `RUSTC_BOOTSTRAP=1` if [`requires_rustc_bootstrap`]. The build preceding the run must use the
/// same environment, otherwise build scripts tracking `RUSTC_BOOTSTRAP` make Cargo compile
/// everything twice.
pub fn test_environment(
    rustc_version: Option<&RustcVersion>,
    command_line: &CargoCommandLine,
) -> EnvironmentVariablesData {
    let old_variables = &command_line.environment_variables;
    if !requires_rustc_bootstrap(rustc_version, command_line) {
        return old_variables.clone();
    }
    let mut envs = old_variables.envs.clone();
    envs.insert(RUSTC_BOOTSTRAP.to_owned(), "1".to_owned());
    EnvironmentVariablesData::create(envs, old_variables.is_pass_parent_envs)
}

/// The channel of a rustup toolchain name such as `nightly-2024-11-01` or
/// `stable-x86_64-unknown-linux-gnu`, `None` for versions and custom toolchains.
fn toolchain_channel(toolchain: &str) -> Option<RustChannel> {
    let name = toolchain.split('-').next().unwrap_or(toolchain);
    match name {
        "stable" => Some(RustChannel::Stable),
        "beta" => Some(RustChannel::Beta),
        "nightly" => Some(RustChannel::Nightly),
        _ => None,
    }
}

/// A version toolchain name (`1.84`, `1.84.0-x86_64-unknown-linux-gnu`) as a full semver.
fn normalize_version(toolchain: &str) -> String {
    let version = toolchain.split('-').next().unwrap_or(toolchain);
    match version.matches('.').count() {
        1 => format!("{version}.0"),
        _ => version.to_owned(),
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

    fn version(version: &str, channel: RustChannel) -> RustcVersion {
        RustcVersion::new(
            version.parse().unwrap(),
            "x86_64-unknown-linux-gnu",
            channel,
        )
    }

    fn doctest_command_line(toolchain: Option<&str>, channel: RustChannel) -> CargoCommandLine {
        let mut command_line = CargoCommandLine::with_arguments(
            "test",
            Utf8PathBuf::from("/project"),
            ["--doc", "--", "foo"].map(str::to_owned).to_vec(),
        );
        command_line.toolchain = toolchain.map(str::to_owned);
        command_line.channel = channel;
        command_line
    }

    #[test]
    fn stable_toolchains_need_rustc_bootstrap() {
        let command_line = doctest_command_line(None, RustChannel::Default);
        for minor in [70, 84, 85, 90, 99] {
            let stable = version(&format!("1.{minor}.0"), RustChannel::Stable);
            assert!(requires_rustc_bootstrap(Some(&stable), &command_line));
            let beta = version(&format!("1.{minor}.0-beta.1"), RustChannel::Beta);
            assert!(requires_rustc_bootstrap(Some(&beta), &command_line));
            let nightly = version(&format!("1.{minor}.0-nightly"), RustChannel::Nightly);
            assert!(!requires_rustc_bootstrap(Some(&nightly), &command_line));
        }
        let old = version("1.69.0", RustChannel::Stable);
        assert!(!requires_rustc_bootstrap(Some(&old), &command_line));
        assert!(requires_rustc_bootstrap(None, &command_line));
    }

    #[test]
    fn explicit_toolchain_decides_rustc_bootstrap() {
        let nightly = version("1.86.0-nightly", RustChannel::Nightly);
        let stable = version("1.86.0", RustChannel::Stable);
        for (toolchain, channel, expected) in [
            (Some("stable"), RustChannel::Default, true),
            (
                Some("beta-x86_64-unknown-linux-gnu"),
                RustChannel::Default,
                true,
            ),
            (Some("1.84"), RustChannel::Default, true),
            (Some("1.99.0"), RustChannel::Default, true),
            (Some("1.65.0"), RustChannel::Default, false),
            (Some("nightly-2025-01-01"), RustChannel::Default, false),
            (None, RustChannel::Stable, true),
            (None, RustChannel::Nightly, false),
        ] {
            let command_line = doctest_command_line(toolchain, channel);
            for project_version in [&nightly, &stable] {
                assert_eq!(
                    requires_rustc_bootstrap(Some(project_version), &command_line),
                    expected,
                    "{toolchain:?} {channel:?}"
                );
            }
        }
    }

    #[test]
    fn test_environment_adds_rustc_bootstrap() {
        let mut command_line = doctest_command_line(None, RustChannel::Default);
        command_line
            .environment_variables
            .envs
            .insert("FOO".to_owned(), "1".to_owned());
        let stable = version("1.84.0", RustChannel::Stable);
        let environment = test_environment(Some(&stable), &command_line);
        assert_eq!(environment.envs.get("FOO").map(String::as_str), Some("1"));
        assert_eq!(
            environment.envs.get(RUSTC_BOOTSTRAP).map(String::as_str),
            Some("1")
        );
        let nightly = version("1.84.0-nightly", RustChannel::Nightly);
        assert_eq!(
            test_environment(Some(&nightly), &command_line),
            command_line.environment_variables
        );
    }
}
