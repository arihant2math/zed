//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/tools/Cargo.kt

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use camino::{Utf8Component, Utf8Path, Utf8PathBuf};
use indexmap::IndexMap;
use regex::Regex;
use rover_base::bundle::RsBundle;
use rover_base::cancel::CancellationToken;
use rover_base::experiments::RsExperiments;
use rover_base::notifications::{Notification, NotificationSeverity, NotificationSink};
use rover_base::openapiext::{
    CommandLineExt, ProcessListener, ProcessOutput, RsDeserializationException, RsPathManager,
    RsProcessExecutionException, RsProcessExecutionExceptionKind,
    RsProcessExecutionOrDeserializationException, RsProcessResult, RsProcessResultExt,
    is_feature_enabled,
};
use rustc_hash::FxHashMap;
use semver::Version;
use serde::de::Error as _;
use serde_json::Value;

use crate::cargo::{CargoConfig, CargoConstants, CfgOptions, EnvValue};
use crate::project::workspace::{
    CargoWorkspace, CargoWorkspaceData, FeatureActivation, FeatureName, Package, PackageId,
    PackageOrigin, StdlibCargo, Target, TargetKind,
};
use crate::toolchain::command_line::emulate_terminal_default;
use crate::toolchain::impl_::{
    BuildMessages, CargoMetadata, CargoMetadataException, CargoMetadataProject, CargoTopMessage,
    CompilerMessage, RustcVersion,
};
use crate::toolchain::rs_toolchain_base::{
    ORIGINAL_RUSTC_BOOTSTRAP, RUSTC_BOOTSTRAP, RUSTC_WRAPPER,
};

const RUSTUP_TOOLCHAIN: &str = "RUSTUP_TOOLCHAIN";
use crate::toolchain::{
    BacktraceMode, CargoCommandLine, EnvironmentVariablesData, ExternalLinter, RsToolchainBase,
    RustChannel,
};
use crate::util::{
    CargoPatch, ParametersListUtil, ToolchainUtilPathExt, ToolchainUtilStrExt, absolute,
};

use super::{NO_ENV, RsTool, RustcExt, Rustup, RustupExt};

/// The Cargo subcommand of Clippy.
const CLIPPY_EXECUTABLE: &str = "cargo-clippy";

pub trait CargoExt {
    fn cargo(&self) -> Cargo;

    /// `xargo` if the project has an `Xargo.toml` and `xargo` is installed, `cargo` otherwise.
    fn cargo_or_wrapper(&self, cargo_project_directory: Option<&Utf8Path>) -> Cargo;
}

impl CargoExt for Arc<dyn RsToolchainBase> {
    fn cargo(&self) -> Cargo {
        Cargo::new(self.clone(), false)
    }

    fn cargo_or_wrapper(&self, cargo_project_directory: Option<&Utf8Path>) -> Cargo {
        let has_xargo_toml = cargo_project_directory
            .is_some_and(|it| it.join(CargoConstants::XARGO_MANIFEST_FILE).is_file());
        let use_wrapper = has_xargo_toml && self.has_executable(Cargo::WRAPPER_NAME);
        Cargo::new(self.clone(), use_wrapper)
    }
}

/// The project state Cargo command lines depend on.
pub trait CargoProjectContext {
    /// The Cargo project a command with `additional_args` run in `working_directory` belongs
    /// to: the only project, or the project containing the `--manifest-path` or the working
    /// directory.
    fn find_cargo_project(
        &self,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<CargoProjectInfo>;

    /// Whether Cargo must not access the network.
    fn use_offline(&self) -> bool;
}

/// What command lines need to know about a Cargo project.
#[derive(Debug, Clone, Default)]
pub struct CargoProjectInfo {
    pub workspace: Option<CargoWorkspace>,
    pub rustc_version: Option<RustcVersion>,
}

/// A context without Cargo projects, for commands not related to any project.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoCargoProjectContext;

impl CargoProjectContext for NoCargoProjectContext {
    fn find_cargo_project(&self, _: &[String], _: Option<&Utf8Path>) -> Option<CargoProjectInfo> {
        None
    }

    fn use_offline(&self) -> bool {
        false
    }
}

/// `org.rust.cargo.test.nocapture`: add `--nocapture` to test commands and show test results in
/// the run tool window instead of a raw console.
pub static TEST_NOCAPTURE_ENABLED: AtomicBool = AtomicBool::new(false);

/// `org.rust.cargo.evaluate.build.scripts.wrapper`: use `RUSTC_WRAPPER` when fetching build
/// script info.
pub static USE_BUILD_SCRIPT_WRAPPER: AtomicBool = AtomicBool::new(true);

static RUST_1_62: LazyLock<Version> = LazyLock::new(|| "1.62.0".parse_semver());
/// `--keep-going` is stable since Cargo 1.74.
static RUST_1_74: LazyLock<Version> = LazyLock::new(|| "1.74.0".parse_semver());

const BUILD_STD_REQUIRES_TARGET: &str = "-Zbuild-std requires --target";

const FEATURES_ACCEPTING_COMMANDS: [&str; 14] = [
    "bench", "build", "check", "doc", "fix", "run", "rustc", "rustdoc", "test", "metadata", "tree",
    "install", "package", "publish",
];

const COLOR_ACCEPTING_COMMANDS: [&str; 12] = [
    "bench", "build", "check", "clean", "clippy", "doc", "install", "publish", "run", "rustc",
    "test", "update",
];

/// A main gateway for executing cargo commands.
///
/// This type is not aware of SDKs or projects, so paths must be provided explicitly. It is
/// impossible to guarantee that paths to the project or executables are valid, because the
/// user can always just `rm ~/.cargo/bin -rf`.
#[derive(Debug, Clone)]
pub struct Cargo {
    toolchain: Arc<dyn RsToolchainBase>,
    executable: Utf8PathBuf,
}

impl RsTool for Cargo {
    fn toolchain(&self) -> &Arc<dyn RsToolchainBase> {
        &self.toolchain
    }

    fn executable(&self) -> &Utf8Path {
        &self.executable
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct BinaryCrate {
    pub name: String,
    pub version: Option<Version>,
}

impl BinaryCrate {
    /// Parses a line of `cargo install --list`, e.g.
    /// - `cargo-expand v1.0.16:`
    /// - `evcxr_repl v0.14.0-alpha.11:`
    /// - `wasm-pack v0.10.3 (/home/josh/dev/wasm-pack):`
    pub fn from(line: &str) -> Option<BinaryCrate> {
        static VERSION_LINE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^(?P<name>[\w-]+) v(?P<version>\d+\.\d+\.\d+(-[\w.]+)?).*$")
                .expect("valid regex")
        });
        let captures = VERSION_LINE.captures(line)?;
        let name = captures.name("name")?.as_str().to_owned();
        let raw_version = captures.name("version")?.as_str();
        Some(BinaryCrate {
            name,
            version: Version::parse(raw_version).ok(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GeneratedFilesHolder {
    pub manifest: Utf8PathBuf,
    pub source_files: Vec<Utf8PathBuf>,
}

/// How [`Cargo::full_project_description_with`] evaluates build scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildScriptsOptions {
    /// With [`FeatureActivation::All`], the optional dependencies of the workspace members are
    /// turned on, so that their proc macros and build scripts are available too. Otherwise
    /// Cargo builds the features it enables by default, sharing the build cache with plain
    /// `cargo check`.
    pub feature_activation: FeatureActivation,
    /// Whether the given `rustc_version` was queried from the toolchain in the project
    /// directory, so there is no need to ask the toolchain again which compiler it runs there.
    pub rustc_version_is_current: bool,
}

impl Default for BuildScriptsOptions {
    fn default() -> BuildScriptsOptions {
        BuildScriptsOptions {
            feature_activation: FeatureActivation::All,
            rustc_version_is_current: false,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CargoProjectDescriptionError {
    #[error(transparent)]
    Execution(#[from] RsProcessExecutionOrDeserializationException),
    #[error(transparent)]
    Metadata(#[from] CargoMetadataException),
}

impl Cargo {
    pub const NAME: &str = "cargo";
    pub const WRAPPER_NAME: &str = "xargo";

    pub fn new(toolchain: Arc<dyn RsToolchainBase>, use_wrapper: bool) -> Cargo {
        let name = if use_wrapper {
            Cargo::WRAPPER_NAME
        } else {
            Cargo::NAME
        };
        let executable = toolchain.path_to_executable(name);
        Cargo {
            toolchain,
            executable,
        }
    }

    fn list_installed_binary_crates(&self) -> Vec<BinaryCrate> {
        let Some(output) = self
            .create_base_command_line(["install", "--list"], None, NO_ENV)
            .execute_with_timeout(Some(self.toolchain.execution_timeout_in_milliseconds()))
        else {
            return Vec::new();
        };
        output
            .stdout_lines()
            .into_iter()
            .filter(|it| !it.starts_with(' '))
            .filter_map(BinaryCrate::from)
            .collect()
    }

    /// The command installing the binary crate `crate_name` for the Cargo project in
    /// `working_directory`.
    pub fn install_binary_crate(
        working_directory: &Utf8Path,
        crate_name: &str,
    ) -> CargoCommandLine {
        CargoCommandLine::for_project(
            working_directory,
            "install",
            vec!["--force".to_owned(), crate_name.to_owned()],
            emulate_terminal_default(),
            None,
            RustChannel::Default,
            EnvironmentVariablesData::default(),
        )
    }

    /// The command adding the dependency `crate_name` with `features` to the Cargo project in
    /// `working_directory`.
    pub fn add_dependency(
        working_directory: &Utf8Path,
        crate_name: &str,
        features: &[String],
    ) -> CargoCommandLine {
        let mut args = vec![crate_name.to_owned()];
        if !features.is_empty() {
            args.push("--features".to_owned());
            args.push(features.join(","));
        }
        CargoCommandLine::for_project(
            working_directory,
            "add",
            args,
            emulate_terminal_default(),
            None,
            RustChannel::Default,
            EnvironmentVariablesData::default(),
        )
    }

    pub fn check_support_for_build_check_all_targets(&self) -> bool {
        let Some(output) = self
            .create_base_command_line(["help", "check"], None, NO_ENV)
            .execute_with_timeout(Some(self.toolchain.execution_timeout_in_milliseconds()))
        else {
            return false;
        };
        output
            .stdout_lines()
            .iter()
            .any(|it| it.contains(" --all-targets "))
    }

    /// Fetches all dependencies and calculates project information.
    ///
    /// This is a potentially long running operation which can legitimately fail due to network
    /// errors or inability to resolve dependencies, so `owner` must be cancelled to kill the
    /// process if it runs for too long.
    pub fn full_project_description(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        project_directory: &Utf8Path,
        build_targets: &[String],
        rustc_version: Option<&RustcVersion>,
        listener_provider: &dyn Fn(CargoCallType) -> Option<Box<dyn ProcessListener>>,
    ) -> Result<ProjectDescription, CargoProjectDescriptionError> {
        self.full_project_description_with(
            context,
            owner,
            project_directory,
            build_targets,
            rustc_version,
            BuildScriptsOptions::default(),
            listener_provider,
        )
    }

    /// [`Cargo::full_project_description`] evaluating build scripts according to `options`.
    #[allow(clippy::too_many_arguments)]
    pub fn full_project_description_with(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        project_directory: &Utf8Path,
        build_targets: &[String],
        rustc_version: Option<&RustcVersion>,
        options: BuildScriptsOptions,
        listener_provider: &dyn Fn(CargoCallType) -> Option<Box<dyn ProcessListener>>,
    ) -> Result<ProjectDescription, CargoProjectDescriptionError> {
        let metadata_listener = listener_provider(CargoCallType::Metadata);
        let raw_data = self.fetch_metadata(
            context,
            owner,
            project_directory,
            build_targets,
            None,
            &EnvironmentVariablesData::default(),
            metadata_listener.as_deref(),
        )?;

        let build_scripts_info = if is_feature_enabled(RsExperiments::EVALUATE_BUILD_SCRIPTS) {
            let listener = listener_provider(CargoCallType::BuildScriptCheck);
            let features = match options.feature_activation {
                FeatureActivation::All => raw_data.optional_dependency_features(),
                FeatureActivation::CargoDefault => Vec::new(),
            };
            self.fetch_build_scripts_info(
                context,
                owner,
                project_directory,
                rustc_version,
                options.rustc_version_is_current,
                &features,
                listener.as_deref(),
            )
        } else {
            BuildMessages::default()
        };

        let (raw_data_adjusted, build_scripts_info_adjusted) =
            replace_paths_symlink_if_needed(raw_data, Some(&build_scripts_info), project_directory);
        let workspace_data =
            CargoMetadata::clean(&raw_data_adjusted, build_scripts_info_adjusted.as_ref())?;
        let status = if build_scripts_info.is_successful {
            ProjectDescriptionStatus::Ok
        } else {
            ProjectDescriptionStatus::BuildScriptEvaluationError
        };
        Ok(ProjectDescription {
            workspace_data,
            status,
            build_script_failures: build_scripts_info.failures().to_vec(),
        })
    }

    /// The workspace members alone, from `cargo metadata --no-deps`, which doesn't resolve
    /// dependencies and so works when [`Cargo::full_project_description`] fails because of
    /// them, e.g. a path dependency whose package was renamed.
    pub fn workspace_members_description(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        project_directory: &Utf8Path,
        build_targets: &[String],
    ) -> Result<CargoWorkspaceData, CargoProjectDescriptionError> {
        let mut raw_data = self.fetch_metadata_with_args(
            context,
            owner,
            project_directory,
            build_targets,
            None,
            &EnvironmentVariablesData::default(),
            &["--no-deps"],
            None,
        )?;
        raw_data.resolve_path_dependencies();
        let (raw_data, _) = replace_paths_symlink_if_needed(raw_data, None, project_directory);
        Ok(CargoMetadata::clean(&raw_data, None)?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fetch_metadata(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        project_directory: &Utf8Path,
        build_targets: &[String],
        toolchain_override: Option<&str>,
        environment_variables: &EnvironmentVariablesData,
        listener: Option<&dyn ProcessListener>,
    ) -> Result<CargoMetadataProject, RsProcessExecutionOrDeserializationException> {
        self.fetch_metadata_with_args(
            context,
            owner,
            project_directory,
            build_targets,
            toolchain_override,
            environment_variables,
            &[],
            listener,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_metadata_with_args(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        project_directory: &Utf8Path,
        build_targets: &[String],
        toolchain_override: Option<&str>,
        environment_variables: &EnvironmentVariablesData,
        extra_args: &[&str],
        listener: Option<&dyn ProcessListener>,
    ) -> Result<CargoMetadataProject, RsProcessExecutionOrDeserializationException> {
        let mut additional_args: Vec<String> =
            ["--verbose", "--format-version", "1", "--all-features"]
                .map(str::to_owned)
                .into();
        additional_args.extend(extra_args.iter().map(|it| (*it).to_owned()));
        for target in build_targets {
            // Only include dependencies of the target platforms
            additional_args.push("--filter-platform".to_owned());
            additional_args.push(target.clone());
        }

        let mut environment_variables = environment_variables.clone();
        if build_targets.iter().any(|it| it.ends_with(".json")) {
            // Cargo only accepts custom target specifications with this unstable flag.
            additional_args.extend(["-Z", "json-target-spec"].map(str::to_owned));
            environment_variables
                .envs
                .entry(RUSTC_BOOTSTRAP.to_owned())
                .or_insert_with(|| "1".to_owned());
        }

        let command_line = CargoCommandLine {
            toolchain: toolchain_override.map(str::to_owned),
            environment_variables,
            ..CargoCommandLine::with_arguments("metadata", project_directory, additional_args)
        };
        let output = self.execute(context, &command_line, owner, None, listener)?;
        let json = output
            .stdout
            .find('{')
            .map_or("", |start| &output.stdout[start..]);
        let project: CargoMetadataProject =
            serde_json::from_str(json).map_err(RsDeserializationException)?;
        Ok(project.convert_paths(|it| self.toolchain.to_local_path(it)))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn vendor_dependencies(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        project_directory: &Utf8Path,
        dst_path: &Utf8Path,
        toolchain_override: Option<&str>,
        environment_variables: &EnvironmentVariablesData,
        listener: Option<&dyn ProcessListener>,
    ) -> RsProcessResult<()> {
        let additional_args = vec!["--respect-source-config".to_owned(), dst_path.to_string()];
        let command_line = CargoCommandLine {
            toolchain: toolchain_override.map(str::to_owned),
            environment_variables: environment_variables.clone(),
            ..CargoCommandLine::with_arguments("vendor", project_directory, additional_args)
        };
        self.execute(context, &command_line, owner, None, listener)?;
        Ok(())
    }

    /// Executes `cargo rustc --print cfg` and parses the output as [`CfgOptions`].
    /// Available since Rust 1.52.
    pub fn get_cfg_option(
        &self,
        owner: &CancellationToken,
        project_directory: Option<&Utf8Path>,
    ) -> RsProcessResult<CfgOptions> {
        self.create_base_command_line(
            ["rustc", "-Z", "unstable-options", "--print", "cfg"],
            project_directory,
            [(RUSTC_BOOTSTRAP, "1")],
        )
        .execute(owner, None, None, None)
        .map(|output| CfgOptions::parse(&output.stdout_lines()))
    }

    /// Executes `cargo config get` and extracts the build targets and environment variables.
    pub fn get_config(
        &self,
        owner: &CancellationToken,
        project_directory: &Utf8Path,
    ) -> Result<CargoConfig, RsProcessExecutionOrDeserializationException> {
        let output = self
            .create_base_command_line(
                ["-Z", "unstable-options", "config", "get"],
                Some(project_directory),
                [(RUSTC_BOOTSTRAP, "1")],
            )
            .execute(owner, None, None, None)?
            .stdout;
        parse_cargo_config(&output, project_directory)
    }

    /// The stable toolchain to compile the project with when `cargo` in the project directory,
    /// running `actual`, would pick a different one than the toolchain the project was analysed
    /// with (`expected`). Proc macros have to be built by the same compiler version as the one
    /// the expander is loaded from.
    fn pinned_toolchain(
        expected: Option<&RustcVersion>,
        actual: Option<&RustcVersion>,
    ) -> Option<String> {
        let expected = expected.filter(|it| it.channel == RustChannel::Stable)?;
        let actual = actual?;
        (actual.semver != expected.semver || actual.channel != expected.channel)
            .then(|| expected.semver.to_string())
    }

    /// Compiles build scripts and proc macros of the workspace. `features` (`member/feature`)
    /// turn on the optional dependencies of workspace members, so that their proc macros and
    /// build scripts are available for analysis too.
    #[allow(clippy::too_many_arguments)]
    fn fetch_build_scripts_info(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        project_directory: &Utf8Path,
        rustc_version: Option<&RustcVersion>,
        rustc_version_is_current: bool,
        features: &[String],
        listener: Option<&dyn ProcessListener>,
    ) -> BuildMessages {
        // `--all-targets` is needed here to compile:
        //   - build scripts even if a crate doesn't contain library or binary targets
        //   - dev dependencies during build script evaluation
        // `--keep-going` is needed here to compile as many proc macro artifacts as possible
        let mut additional_args: Vec<String> =
            ["--message-format", "json", "--workspace", "--all-targets"]
                .map(str::to_owned)
                .into();
        let semver = rustc_version.map(|it| &it.semver);
        let mut env_map = IndexMap::new();
        if semver.is_some_and(|it| *it >= *RUST_1_74) {
            additional_args.push("--keep-going".to_owned());
        } else if semver.is_some_and(|it| *it >= *RUST_1_62) {
            additional_args.extend(["-Z", "unstable-options", "--keep-going"].map(str::to_owned));
            env_map.insert(RUSTC_BOOTSTRAP.to_owned(), "1".to_owned());
            // `RUSTC_BOOTSTRAP=1` is only needed for `cargo` and shouldn't be propagated to the
            // `rustc` calls since it may produce different results. So the original value is
            // kept in `INTELLIJ_ORIGINAL_RUSTC_BOOTSTRAP` to be restored (if needed) for `rustc`
            // calls by the native helper binary.
            //
            // See https://github.com/intellij-rust/intellij-rust/issues/9700
            if let Ok(original_rustc_bootstrap_value) = env::var(RUSTC_BOOTSTRAP) {
                env_map.insert(
                    ORIGINAL_RUSTC_BOOTSTRAP.to_owned(),
                    original_rustc_bootstrap_value,
                );
            }
        }
        let current_version = match rustc_version {
            Some(version) if rustc_version_is_current => Some(version.clone()),
            Some(_) => self
                .toolchain
                .rustc()
                .query_version(Some(project_directory)),
            None => None,
        };
        if let Some(rustup_toolchain) =
            Cargo::rustup_toolchain_to_match(rustc_version, current_version.as_ref())
        {
            env_map.insert(RUSTUP_TOOLCHAIN.to_owned(), rustup_toolchain);
        }
        if let Some(wrapper) = RsPathManager::build_script_wrapper(false)
            && USE_BUILD_SCRIPT_WRAPPER.load(Ordering::Relaxed)
        {
            env_map.insert(RUSTC_WRAPPER.to_owned(), wrapper.display().to_string());
        }

        let mut command_line = CargoCommandLine {
            environment_variables: EnvironmentVariablesData::create(env_map, true),
            toolchain: Cargo::pinned_toolchain(rustc_version, current_version.as_ref()),
            ..CargoCommandLine::with_arguments("check", project_directory, additional_args)
        };

        // Cargo rejects the whole invocation, before compiling anything, if it cannot apply the
        // features (e.g. `member/feature` with the resolver of version 1 from a member directory).
        let rejected = |result: &RsProcessResult<ProcessOutput>| {
            matches!(
                result,
                Err(RsProcessExecutionException {
                    kind: RsProcessExecutionExceptionKind::ProcessAborted { output },
                    ..
                }) if !output.stdout.contains('{')
            )
        };
        if !features.is_empty() {
            command_line
                .additional_arguments
                .extend(["--features".to_owned(), features.join(",")]);
        }
        let mut features = features;
        // Artifacts of dependencies may disappear while Cargo runs, e.g. when another Cargo
        // process cleans or rebuilds the same target directory. rustc then fails with
        // `extern location for <crate> does not exist`; a second run rebuilds the artifacts.
        let mut attempts_left = 2;
        let process_output = loop {
            attempts_left -= 1;
            let mut process_result = self.execute(context, &command_line, owner, None, listener);
            if !features.is_empty() && !owner.is_cancelled() && rejected(&process_result) {
                features = &[];
                if let Some(index) = command_line
                    .additional_arguments
                    .iter()
                    .position(|it| it == "--features")
                {
                    command_line.additional_arguments.drain(index..index + 2);
                }
                process_result = self.execute(context, &command_line, owner, None, listener);
            }
            let mut process_result = process_result.ignore_exit_code();
            // Older Cargo versions only build the standard library from source (`build-std` in
            // `.cargo/config.toml`) for an explicit `--target`
            if let Ok(output) = &process_result
                && output.exit_code != 0
                && output.stderr.contains(BUILD_STD_REQUIRES_TARGET)
                && !command_line
                    .additional_arguments
                    .iter()
                    .any(|it| it == "--target")
                && let Some(rustc_version) = rustc_version
            {
                command_line
                    .additional_arguments
                    .extend(["--target".to_owned(), rustc_version.host.clone()]);
                process_result = self
                    .execute(context, &command_line, owner, None, listener)
                    .ignore_exit_code();
            }
            let process_output = match process_result {
                Ok(output) => output,
                Err(error) => {
                    tracing::warn!("Build script evaluation failed: {error}");
                    return BuildMessages::failed();
                }
            };
            if attempts_left == 0 || !has_missing_extern_location(&process_output) {
                break process_output;
            }
            tracing::info!("Re-running build script evaluation because of missing artifacts");
        };
        if process_output.exit_code != 0 {
            tracing::warn!(
                "Build script evaluation failed with exit code {}",
                process_output.exit_code
            );
        }

        let mut messages: FxHashMap<PackageId, Vec<CompilerMessage>> = FxHashMap::default();
        let mut failures = Vec::new();
        for line in process_output.stdout_lines() {
            let Ok(json) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if !json.is_object() {
                continue;
            }
            if let Some(failure) = build_script_compilation_error(&json) {
                failures.push(failure);
            }
            if let Some(message) = CompilerMessage::from_json(&json) {
                let message = message.convert_paths(|it| self.toolchain.to_local_path(it));
                messages
                    .entry(message.package_id().clone())
                    .or_default()
                    .push(message);
            }
        }
        failures.extend(build_script_run_failures(&process_output.stderr));
        BuildMessages::new(messages, process_output.exit_code == 0).with_failures(failures)
    }

    /// The rustup toolchain that makes the proxies in the project directory, which run `actual`,
    /// use the compiler described by `expected`, if rustup would pick another one there. The
    /// artifacts of proc macros must be built by the compiler whose sysroot provides the
    /// expander.
    fn rustup_toolchain_to_match(
        expected: Option<&RustcVersion>,
        actual: Option<&RustcVersion>,
    ) -> Option<String> {
        let expected = expected?;
        let actual = actual?;
        if actual.semver == expected.semver && actual.commit_hash == expected.commit_hash {
            return None;
        }
        match expected.channel {
            RustChannel::Stable => Some(expected.semver.to_string()),
            RustChannel::Beta | RustChannel::Nightly => {
                let date = expected.commit_date?;
                Some(format!("{}-{date}", expected.channel))
            }
            RustChannel::Default | RustChannel::Dev => None,
        }
    }

    /// Runs `cargo init` in `directory`, creating a binary or a library crate.
    pub fn init(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        directory: &Utf8Path,
        name: &str,
        create_binary: bool,
        vcs: Option<&str>,
    ) -> RsProcessResult<GeneratedFilesHolder> {
        let crate_type = if create_binary { "--bin" } else { "--lib" };
        let mut args = vec![crate_type.to_owned(), "--name".to_owned(), name.to_owned()];
        if let Some(vcs) = vcs {
            args.push("--vcs".to_owned());
            args.push(vcs.to_owned());
        }
        args.push(directory.to_string());

        let command_line = CargoCommandLine::with_arguments("init", directory, args);
        self.execute(context, &command_line, owner, None, None)?;

        let file_name = if create_binary { "main.rs" } else { "lib.rs" };
        let source_files = existing_files(directory, &[file_name]);
        Ok(generated_files(directory, source_files))
    }

    /// Runs `cargo generate` in `directory` with the template at `template_url`.
    pub fn generate(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        directory: &Utf8Path,
        name: &str,
        template_url: &str,
        vcs: Option<&str>,
    ) -> RsProcessResult<GeneratedFilesHolder> {
        let mut args: Vec<String> = [
            "--name",
            name,
            "--git",
            template_url,
            // Generate in the current directory
            "--init",
            // Prevent cargo-generate from converting hyphens in the name to underscores
            "--force",
        ]
        .map(str::to_owned)
        .into();
        if let Some(vcs) = vcs {
            args.push("--vcs".to_owned());
            args.push(vcs.to_owned());
        }

        let command_line = CargoCommandLine::with_arguments("generate", directory, args);
        self.execute(context, &command_line, owner, None, None)?;

        let source_files = existing_files(directory, &["main.rs", "lib.rs"]);
        Ok(generated_files(directory, source_files))
    }

    /// Runs `cargo check` or `cargo clippy` with JSON output. Only failures to start the
    /// process are errors.
    ///
    /// The features enabled in the project model are passed to Cargo, `RUST_BACKTRACE` is left
    /// alone, and test targets are not checked when the project cannot build the test harness
    /// (`no_std` crates and custom targets).
    pub fn check_project(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        args: &CargoCheckArgs,
        notifications: &dyn NotificationSink,
    ) -> RsProcessResult<ProcessOutput> {
        let check_command = if self.use_clippy(args, notifications) {
            "clippy"
        } else {
            "check"
        };
        // `cargo +channel` needs the `rustup` proxy
        let channel = if self.toolchain.is_rustup_available() {
            args.channel
        } else {
            RustChannel::Default
        };
        let envs = EnvironmentVariablesData::create(
            args.envs
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            true,
        );

        match &args.kind {
            CargoCheckArgsKind::SpecificTarget { target } => {
                let mut arguments = vec!["--message-format=json".to_owned()];
                arguments.extend(feature_arguments([target.pkg().clone()], false));
                if *target.kind() != TargetKind::Test {
                    // Check `#[test]`/`#[cfg(test)]`
                    arguments.push("--tests".to_owned());
                }
                arguments.extend(ParametersListUtil::parse(&args.extra_arguments));
                let command_line = CargoCommandLine {
                    backtrace_mode: BacktraceMode::No,
                    ..CargoCommandLine::for_target(
                        target,
                        check_command,
                        arguments,
                        channel,
                        envs,
                        false,
                    )
                };
                self.execute(context, &command_line, owner, None, None)
                    .ignore_exit_code()
            }
            CargoCheckArgsKind::FullWorkspace { all_targets } => {
                let directory = &args.cargo_project_directory;
                let workspace = context
                    .find_cargo_project(&[], Some(directory))
                    .and_then(|it| it.workspace);
                let features = workspace.as_ref().map_or_else(Vec::new, |workspace| {
                    let members = workspace
                        .packages()
                        .filter(|it| it.origin() == PackageOrigin::Workspace);
                    feature_arguments(members, true)
                });
                let command_line = |all_targets: bool| {
                    let mut arguments =
                        vec!["--message-format=json".to_owned(), "--all".to_owned()];
                    if all_targets {
                        arguments.push("--all-targets".to_owned());
                    }
                    arguments.extend(features.iter().cloned());
                    arguments.extend(ParametersListUtil::parse(&args.extra_arguments));
                    CargoCommandLine {
                        channel,
                        environment_variables: envs.clone(),
                        backtrace_mode: BacktraceMode::No,
                        ..CargoCommandLine::with_arguments(
                            check_command,
                            directory.clone(),
                            arguments,
                        )
                    }
                };
                let all_targets = *all_targets
                    && workspace.as_ref().is_none_or(supports_test_harness)
                    && self.check_support_for_build_check_all_targets();
                let output = self
                    .execute(context, &command_line(all_targets), owner, None, None)
                    .ignore_exit_code()?;
                if all_targets && !output.is_cancelled && is_test_harness_failure(&output) {
                    tracing::info!("the test harness cannot be built in `{directory}`");
                    return self
                        .execute(context, &command_line(false), owner, None, None)
                        .ignore_exit_code();
                }
                Ok(output)
            }
        }
    }

    /// Whether the linter runs `cargo clippy`: Clippy is selected and installed, by `rustup`
    /// or along with the toolchain.
    fn use_clippy(&self, args: &CargoCheckArgs, notifications: &dyn NotificationSink) -> bool {
        if args.linter != ExternalLinter::Clippy {
            return false;
        }
        if self.toolchain.is_rustup_available() {
            return !Rustup::check_need_install_clippy(
                Some(&self.toolchain),
                &args.cargo_project_directory,
                notifications,
            );
        }
        let installed = self.toolchain.has_executable(CLIPPY_EXECUTABLE)
            || self.toolchain.has_cargo_executable(CLIPPY_EXECUTABLE)
            || env::var_os("PATH").is_some_and(|path| {
                env::split_paths(&path)
                    .filter_map(|it| Utf8PathBuf::from_path_buf(it).ok())
                    .any(|dir| dir.has_executable(CLIPPY_EXECUTABLE))
            });
        if !installed {
            notifications.notify(Notification::new(
                "",
                RsBundle::message("notification.content.not.installed", &[&"Clippy"]),
                NotificationSeverity::Error,
            ));
        }
        installed
    }

    pub fn to_colored_command_line(
        &self,
        context: &dyn CargoProjectContext,
        command_line: &CargoCommandLine,
    ) -> Command {
        self.to_general_command_line_with_colors(context, command_line, true)
    }

    pub fn to_general_command_line(
        &self,
        context: &dyn CargoProjectContext,
        command_line: &CargoCommandLine,
    ) -> Command {
        self.to_general_command_line_with_colors(context, command_line, false)
    }

    fn to_general_command_line_with_colors(
        &self,
        context: &dyn CargoProjectContext,
        command_line: &CargoCommandLine,
        colors: bool,
    ) -> Command {
        let command_line = Cargo::patch_args(command_line, context, colors);
        let mut parameters = Vec::new();
        if command_line.channel != RustChannel::Default {
            parameters.push(format!("+{}", command_line.channel));
        } else if let Some(toolchain) = &command_line.toolchain {
            parameters.push(format!("+{toolchain}"));
        }
        if context.use_offline() {
            let cargo_project = context.find_cargo_project(
                &command_line.additional_arguments,
                Some(&command_line.working_directory),
            );
            if cargo_project.is_some_and(|it| it.rustc_version.is_some()) {
                parameters.push("--offline".to_owned());
            }
        }
        parameters.push(command_line.command.clone());
        parameters.extend(command_line.additional_arguments.iter().cloned());

        let rustc_executable = self.toolchain.rustc().executable().to_string();
        // `with_sudo` is only passed with the build tool window since elevated processes
        // don't support error stream redirection,
        // see https://github.com/intellij-rust/intellij-rust/issues/7320
        let with_sudo =
            is_feature_enabled(RsExperiments::BUILD_TOOL_WINDOW) && command_line.with_sudo;
        let mut general_command_line = self.toolchain.create_general_command_line(
            &self.executable,
            &command_line.working_directory,
            command_line.redirect_input_from.as_deref(),
            command_line.backtrace_mode,
            &command_line.environment_variables,
            &parameters,
            with_sudo,
            true,
        );
        general_command_line.env("RUSTC", rustc_executable);
        general_command_line
    }

    fn execute(
        &self,
        context: &dyn CargoProjectContext,
        command_line: &CargoCommandLine,
        owner: &CancellationToken,
        stdin: Option<&[u8]>,
        listener: Option<&dyn ProcessListener>,
    ) -> RsProcessResult<ProcessOutput> {
        let command_line = CargoCommandLine {
            emulate_terminal: false,
            ..command_line.clone()
        };
        self.to_general_command_line(context, &command_line)
            .execute(owner, stdin, None, listener)
    }

    pub fn install_cargo_generate(
        &self,
        owner: &CancellationToken,
        listener: &dyn ProcessListener,
    ) -> RsProcessResult<()> {
        self.create_base_command_line(["install", "cargo-generate"], None, NO_ENV)
            .execute(owner, None, None, Some(listener))
            .ignore_exit_code()
            .map(|_| ())
    }

    pub fn check_need_install_cargo_generate(&self) -> bool {
        let min_version = "0.9.0".parse_semver();
        self.check_binary_crate_is_not_installed("cargo-generate", Some(&min_version))
    }

    fn check_binary_crate_is_not_installed(
        &self,
        crate_name: &str,
        min_version: Option<&Version>,
    ) -> bool {
        let installed = self.list_installed_binary_crates().into_iter().any(|it| {
            it.name == crate_name
                && min_version.is_none_or(|min| it.version.as_ref().is_some_and(|it| it >= min))
        });
        !installed
    }

    /// A patch applying [`Cargo::patch_args`] with colors.
    pub fn get_cargo_common_patch(
        context: Arc<dyn CargoProjectContext + Send + Sync>,
    ) -> CargoPatch {
        Arc::new(move |it| Cargo::patch_args(&it, context.as_ref(), true))
    }

    /// Adds the arguments implied by the command line options and the project: `--all-features`
    /// and `--nocapture` for tests, the required features of the selected targets and forced
    /// colors.
    pub fn patch_args(
        command_line: &CargoCommandLine,
        context: &dyn CargoProjectContext,
        colors: bool,
    ) -> CargoCommandLine {
        let (mut pre, mut post) = command_line.split_on_double_dash();
        let command = command_line.command.as_str();
        let additional_arguments = &command_line.additional_arguments;

        if command == "test" || command == "bench" {
            if command_line.all_features && !pre.iter().any(|it| it == "--all-features") {
                pre.push("--all-features".to_owned());
            }
            if TEST_NOCAPTURE_ENABLED.load(Ordering::Relaxed)
                && !post.iter().any(|it| it == "--nocapture")
            {
                post.insert(0, "--nocapture".to_owned());
            }
        }

        if command_line.required_features && FEATURES_ACCEPTING_COMMANDS.contains(&command) {
            let working_directory = &command_line.working_directory;
            let cargo_package = context
                .find_cargo_project(additional_arguments, Some(working_directory))
                .and_then(|project| {
                    find_cargo_package(
                        project.workspace.as_ref(),
                        additional_arguments,
                        Some(working_directory),
                    )
                });
            if let Some(cargo_package) = cargo_package {
                if *working_directory != cargo_package.root_directory() {
                    let manifest_idx = pre.iter().position(|it| it == "--manifest-path");
                    let package_idx = pre.iter().position(|it| it == "--package");
                    if let (None, Some(package_idx)) = (manifest_idx, package_idx) {
                        pre.remove(package_idx); // remove `--package`
                        if package_idx < pre.len() {
                            pre.remove(package_idx); // remove the package name
                        }
                        pre.push("--manifest-path".to_owned());
                        let manifest = cargo_package
                            .root_directory()
                            .join(CargoConstants::MANIFEST_FILE);
                        pre.push(absolute(&manifest).into_string());
                    }
                }
                let mut features: Vec<String> = Vec::new();
                for target in find_cargo_targets(&cargo_package, additional_arguments) {
                    for feature in target.required_features() {
                        if !features.contains(feature) {
                            features.push(feature.clone());
                        }
                    }
                }
                if !features.is_empty() {
                    pre.push(format!("--features={}", features.join(",")));
                }
            }
        }

        let force_colors = colors
            && COLOR_ACCEPTING_COMMANDS.contains(&command)
            && !additional_arguments
                .iter()
                .any(|it| it.starts_with("--color"));
        if force_colors {
            pre.insert(0, "--color=always".to_owned());
        }

        let additional_arguments = if post.is_empty() {
            pre
        } else {
            pre.into_iter()
                .chain(std::iter::once("--".to_owned()))
                .chain(post)
                .collect()
        };
        CargoCommandLine {
            additional_arguments,
            ..command_line.clone()
        }
    }

    pub fn check_need_install_grcov(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        notifications: &dyn NotificationSink,
    ) -> bool {
        let crate_name = RsBundle::message("notification.content.grcov", &[]);
        Cargo::check_need_install_binary_crate_with_version(
            toolchain,
            &crate_name,
            "0.7.0",
            "notification.content.need.at.least4",
            notifications,
        )
    }

    pub fn check_need_install_cargo_expand(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        notifications: &dyn NotificationSink,
    ) -> bool {
        let crate_name = RsBundle::message("notification.content.cargo.expand", &[]);
        Cargo::check_need_install_binary_crate_with_version(
            toolchain,
            &crate_name,
            "1.0.0",
            "notification.content.need.at.least3",
            notifications,
        )
    }

    pub fn check_need_install_evcxr(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        notifications: &dyn NotificationSink,
    ) -> bool {
        Cargo::check_need_install_binary_crate_with_version(
            toolchain,
            "evcxr_repl",
            "0.14.2",
            "notification.content.need.at.least2",
            notifications,
        )
    }

    pub fn check_need_install_wasm_pack(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        notifications: &dyn NotificationSink,
    ) -> bool {
        let crate_name = RsBundle::message("notification.content.wasm.pack", &[]);
        Cargo::check_need_install_binary_crate_with_version(
            toolchain,
            &crate_name,
            "0.9.1",
            "notification.content.need.at.least",
            notifications,
        )
    }

    fn check_need_install_binary_crate_with_version(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        crate_name: &str,
        min_version: &str,
        message_key: &str,
        notifications: &dyn NotificationSink,
    ) -> bool {
        let min_version = min_version.parse_semver();
        let message = RsBundle::message(message_key, &[&crate_name, &min_version.to_string()]);
        Cargo::check_need_install_binary_crate(
            toolchain,
            crate_name,
            NotificationSeverity::Error,
            Some(&message),
            Some(&min_version),
            notifications,
        )
    }

    fn check_need_install_binary_crate(
        toolchain: Option<&Arc<dyn RsToolchainBase>>,
        crate_name: &str,
        notification_type: NotificationSeverity,
        message: Option<&str>,
        min_version: Option<&Version>,
        notifications: &dyn NotificationSink,
    ) -> bool {
        let Some(cargo) = toolchain.map(|it| it.cargo()) else {
            return false;
        };
        let need_install = cargo.check_binary_crate_is_not_installed(crate_name, min_version);

        if need_install {
            notifications.notify(
                Notification::new(
                    RsBundle::message("notification.title.code.code.not.installed", &[&crate_name]),
                    message.unwrap_or_default(),
                    notification_type,
                )
                .with_action(
                    format!("InstallBinaryCrateAction:{crate_name}"),
                    RsBundle::message("action.install.text", &[]),
                ),
            );
        }

        need_install
    }
}

/// Runs Cargo in the context of a project to fetch the standard library.
pub struct StdlibCargoInProject<'a> {
    pub cargo: &'a Cargo,
    pub context: &'a dyn CargoProjectContext,
    pub owner: &'a CancellationToken,
}

impl StdlibCargo for StdlibCargoInProject<'_> {
    fn fetch_metadata(
        &self,
        project_directory: &Utf8Path,
        build_targets: &[String],
        toolchain_override: Option<&str>,
        environment: &[(&str, &str)],
        offline: bool,
    ) -> anyhow::Result<CargoMetadataProject> {
        let environment_variables = environment_variables(environment);
        let extra_args: &[&str] = if offline { &["--offline"] } else { &[] };
        Ok(self.cargo.fetch_metadata_with_args(
            self.context,
            self.owner,
            project_directory,
            build_targets,
            toolchain_override,
            &environment_variables,
            extra_args,
            None,
        )?)
    }

    fn vendor_dependencies(
        &self,
        project_directory: &Utf8Path,
        dst_path: &Utf8Path,
        toolchain_override: Option<&str>,
        environment: &[(&str, &str)],
    ) -> anyhow::Result<()> {
        let environment_variables = environment_variables(environment);
        Ok(self.cargo.vendor_dependencies(
            self.context,
            self.owner,
            project_directory,
            dst_path,
            toolchain_override,
            &environment_variables,
            None,
        )?)
    }
}

fn environment_variables(environment: &[(&str, &str)]) -> EnvironmentVariablesData {
    let envs = environment
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    EnvironmentVariablesData::create(envs, true)
}

/// The arguments of an external linter run. Used as a cache key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoCheckArgs {
    pub linter: ExternalLinter,
    pub cargo_project_directory: Utf8PathBuf,
    pub extra_arguments: String,
    pub channel: RustChannel,
    pub envs: BTreeMap<String, String>,
    pub kind: CargoCheckArgsKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CargoCheckArgsKind {
    SpecificTarget { target: Target },
    FullWorkspace { all_targets: bool },
}

impl CargoCheckArgs {
    /// Arguments for checking `target` with the external linter settings.
    pub fn for_target(
        target: &Target,
        linter: ExternalLinter,
        extra_arguments: &str,
        channel: RustChannel,
        envs: BTreeMap<String, String>,
    ) -> CargoCheckArgs {
        CargoCheckArgs {
            linter,
            cargo_project_directory: target.pkg().workspace().content_root().to_owned(),
            extra_arguments: extra_arguments.to_owned(),
            channel,
            envs,
            kind: CargoCheckArgsKind::SpecificTarget {
                target: target.clone(),
            },
        }
    }

    /// Arguments for checking the whole Cargo project in `working_directory` with the external
    /// linter settings.
    pub fn for_cargo_project(
        working_directory: &Utf8Path,
        compile_all_targets: bool,
        linter: ExternalLinter,
        extra_arguments: &str,
        channel: RustChannel,
        envs: BTreeMap<String, String>,
    ) -> CargoCheckArgs {
        CargoCheckArgs {
            linter,
            cargo_project_directory: working_directory.to_owned(),
            extra_arguments: extra_arguments.to_owned(),
            channel,
            envs,
            kind: CargoCheckArgsKind::FullWorkspace {
                all_targets: compile_all_targets,
            },
        }
    }
}

/// `--no-default-features --features ...` enabling exactly the features the project model
/// enables for `packages`, so that the linter checks the code Rover analyzes. Nothing when
/// these are the features Cargo enables anyway, which keeps the build cache shared with plain
/// Cargo commands. Features are prefixed with their package name when `qualified`.
fn feature_arguments(packages: impl IntoIterator<Item = Package>, qualified: bool) -> Vec<String> {
    let mut is_default = true;
    let mut features = Vec::new();
    for package in packages {
        let state = package.feature_state();
        let mut enabled: Vec<&FeatureName> = if state.is_empty() {
            package.cargo_enabled_features().iter().collect()
        } else {
            let enabled: Vec<&FeatureName> = state
                .iter()
                .filter(|(_, state)| state.is_enabled())
                .map(|(name, _)| name)
                .collect();
            is_default &= enabled.len() == package.cargo_enabled_features().len()
                && enabled
                    .iter()
                    .all(|it| package.cargo_enabled_features().contains(*it));
            enabled
        };
        enabled.sort();
        features.extend(enabled.into_iter().map(|feature| {
            if qualified {
                format!("{}/{feature}", package.name())
            } else {
                feature.clone()
            }
        }));
    }
    if is_default {
        return Vec::new();
    }
    let mut arguments = vec!["--no-default-features".to_owned()];
    if !features.is_empty() {
        arguments.push("--features".to_owned());
        arguments.push(features.join(","));
    }
    arguments
}

/// Whether the targets of `workspace` can be compiled as tests: custom targets without
/// `std`, like `thumbv7em-none-eabihf` or a `.json` target specification, have no `test`
/// crate.
fn supports_test_harness(workspace: &CargoWorkspace) -> bool {
    let is_custom_target =
        |target: &String| target.ends_with(".json") || target.split('-').any(|part| part == "none");
    !workspace
        .cfg_options()
        .is_name_value_enabled("target_os", "none")
        && !workspace
            .cargo_config()
            .build_targets
            .iter()
            .any(is_custom_target)
}

/// Whether a run with `--all-targets` failed because the test harness of a `no_std` crate
/// cannot be built: the `test` crate is missing, or the panic handler of the crate clashes
/// with the one of `std`.
fn is_test_harness_failure(output: &ProcessOutput) -> bool {
    output.stdout_lines().into_iter().any(|line| {
        let Some(message) = serde_json::from_str::<Value>(line)
            .ok()
            .and_then(|json| CargoTopMessage::from_json(&json))
        else {
            return false;
        };
        let message = message.message;
        match message.code.as_ref().map(|it| it.code.as_str()) {
            Some("E0463") => {
                message.message.contains("`test`") || message.message.contains("`std`")
            }
            Some("E0152") => message.message.contains("duplicate lang item"),
            _ => false,
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CargoCallType {
    Metadata,
    BuildScriptCheck,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDescription {
    pub workspace_data: CargoWorkspaceData,
    pub status: ProjectDescriptionStatus,
    /// Reports of build scripts that failed to compile or to run.
    pub build_script_failures: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectDescriptionStatus {
    BuildScriptEvaluationError,
    Ok,
}

/// The workspace package a command with `additional_args` run in `working_directory` is for:
/// the only workspace package, the one selected with `--package`, or the one rooted at the
/// working directory.
pub fn find_cargo_package(
    workspace: Option<&CargoWorkspace>,
    additional_args: &[String],
    working_directory: Option<&Utf8Path>,
) -> Option<Package> {
    let packages: Vec<Package> = workspace
        .map(|it| {
            it.packages()
                .filter(|it| it.origin() == PackageOrigin::Workspace)
                .collect()
        })
        .unwrap_or_default();

    if let [package] = packages.as_slice() {
        return Some(package.clone());
    }

    let package_name = additional_args
        .iter()
        .position(|it| it == "--package")
        .and_then(|idx| additional_args.get(idx + 1));
    if let Some(package_name) = package_name {
        return packages.into_iter().find(|it| it.name() == package_name);
    }

    packages
        .into_iter()
        .find(|it| working_directory.is_some_and(|dir| it.root_directory() == dir))
}

/// The targets of `cargo_package` selected by target options in `additional_args`.
pub fn find_cargo_targets(cargo_package: &Package, additional_args: &[String]) -> Vec<Target> {
    let has_target = |option: &str, name: &str| {
        additional_args.contains(&format!("{option}={name}"))
            || additional_args
                .windows(2)
                .any(|pair| pair[0] == option && pair[1] == name)
    };
    cargo_package
        .targets()
        .filter(|target| match target.kind() {
            TargetKind::Bin => has_target("--bin", target.name()),
            TargetKind::Test => has_target("--test", target.name()),
            TargetKind::ExampleBin | TargetKind::ExampleLib(_) => {
                has_target("--example", target.name())
            }
            TargetKind::Bench => has_target("--bench", target.name()),
            TargetKind::Lib(_) => additional_args.iter().any(|it| it == "--lib"),
            TargetKind::CustomBuild | TargetKind::Unknown => false,
        })
        .collect()
}

/// The rendered error of a `compiler-message` from compiling a build script.
fn build_script_compilation_error(json: &Value) -> Option<String> {
    if json.get("reason")?.as_str()? != "compiler-message" {
        return None;
    }
    let is_build_script = json
        .get("target")?
        .get("kind")?
        .as_array()?
        .iter()
        .any(|it| it.as_str() == Some("custom-build"));
    let message = json.get("message")?;
    if !is_build_script || message.get("level")?.as_str()? != "error" {
        return None;
    }
    let rendered = message.get("rendered")?.as_str()?.trim_end();
    Some(rendered.to_owned())
}

/// The reports of build scripts that failed to run, e.g.
///
/// ```text
/// error: failed to run custom build command for `foo v0.1.0 (/path/to/foo)`
///
/// Caused by:
///   process didn't exit successfully: `/path/to/build-script-build` (exit status: 1)
///   --- stderr
///   libfoo not found
/// ```
fn build_script_run_failures(stderr: &str) -> Vec<String> {
    let mut failures = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in stderr.lines() {
        let is_top_level = line.starts_with("error") || line.starts_with("warning");
        if is_top_level && let Some(lines) = current.take() {
            failures.push(lines.join("\n").trim_end().to_owned());
        }
        if line.starts_with("error: failed to run custom build command for") {
            current = Some(vec![line]);
        } else if let Some(lines) = &mut current {
            lines.push(line);
        }
    }
    if let Some(lines) = current {
        failures.push(lines.join("\n").trim_end().to_owned());
    }
    failures
}

fn parse_cargo_config(
    output: &str,
    project_directory: &Utf8Path,
) -> Result<CargoConfig, RsProcessExecutionOrDeserializationException> {
    let deserialization_error = |error: &dyn std::fmt::Display| {
        tracing::error!("Failed to parse `cargo config get` output: {error}");
        RsProcessExecutionOrDeserializationException::from(RsDeserializationException(
            serde_json::Error::custom(error.to_string()),
        ))
    };
    let tree: toml::Table =
        toml::from_str(output).map_err(|error| deserialization_error(&error))?;

    let mut env = FxHashMap::default();
    if let Some(toml::Value::Table(fields)) = tree.get("env") {
        for (key, value) in fields {
            // The value is either a string or a table with additional `force` and `relative`
            // params, see https://doc.rust-lang.org/cargo/reference/config.html#env
            let value = match value {
                toml::Value::String(value) => EnvValue::new(value.clone()),
                toml::Value::Table(_) => value
                    .clone()
                    .try_into::<EnvValue>()
                    .map_err(|error| deserialization_error(&error))?,
                _ => continue,
            };
            env.insert(key.clone(), value);
        }
    }

    let build_targets = get_build_targets(&tree)
        .into_iter()
        .map(|it| {
            // A build target ending with `.json` is a custom target. Its path is made absolute
            // to not depend on the working directory, e.g. when fetching the stdlib metadata for
            // the same build target.
            if it.ends_with(".json") {
                absolute(&project_directory.join(&it))
                    .into_string()
                    .replace('\\', "/")
            } else {
                it
            }
        })
        .collect();
    let rustflags = |table: Option<&toml::Value>| -> Option<Vec<String>> {
        match table?.get("rustflags")? {
            toml::Value::String(flags) => {
                Some(flags.split_whitespace().map(str::to_owned).collect())
            }
            toml::Value::Array(flags) => Some(
                flags
                    .iter()
                    .filter_map(|it| it.as_str().map(str::to_owned))
                    .collect(),
            ),
            _ => None,
        }
    };
    let build_rustflags = rustflags(tree.get("build")).unwrap_or_default();
    let target_rustflags = tree
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(target, table)| Some((target.clone(), rustflags(Some(table))?)))
        .collect();
    Ok(CargoConfig {
        build_targets,
        env,
        build_rustflags,
        target_rustflags,
    })
}

fn get_build_targets(tree: &toml::Table) -> Vec<String> {
    let build_target_node = tree
        .get("build")
        .and_then(|it| it.as_table())
        .and_then(|it| it.get("target"));
    match build_target_node {
        Some(toml::Value::String(target)) => vec![target.clone()],
        Some(toml::Value::Array(targets)) => targets
            .iter()
            .map(|it| match it {
                toml::Value::String(target) => target.clone(),
                other => other.to_string(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// If the project directory is a symlink `source` to a directory `target`, `cargo metadata`
/// inside `source` reports `target` paths. They are replaced with `source` paths, since files
/// inside `source` are indexed and files inside `target` are not.
fn replace_paths_symlink_if_needed(
    project: CargoMetadataProject,
    build_messages: Option<&BuildMessages>,
    project_directory_rel: &Utf8Path,
) -> (CargoMetadataProject, Option<BuildMessages>) {
    let project_directory = absolute(project_directory_rel);
    let workspace_root = project.workspace_root.clone();

    if project_directory.as_str() == workspace_root {
        return (project, build_messages.cloned());
    }

    // If the project directory doesn't resolve to the directory reported by Cargo, there's
    // something special with the workspace, and we don't want to assume anything.
    let is_same_file = match (
        fs::canonicalize(&project_directory),
        fs::canonicalize(&workspace_root),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !is_same_file {
        return (project, build_messages.cloned());
    }

    // Otherwise, it's just a normal symlink.
    let normalised_workspace = normalize(&project_directory).into_string();
    let replacer = |path: &str| match path.strip_prefix(workspace_root.as_str()) {
        Some(rest) => format!("{normalised_workspace}{rest}"),
        None => path.to_owned(),
    };
    (
        project.replace_paths(replacer),
        build_messages.map(|it| it.replace_paths(replacer)),
    )
}

/// Removes `.` and `..` components of `path` lexically.
fn normalize(path: &Utf8Path) -> Utf8PathBuf {
    let mut result = Utf8PathBuf::new();
    for component in path.components() {
        match component {
            Utf8Component::CurDir => {}
            Utf8Component::ParentDir => {
                if !result.pop() {
                    result.push(component);
                }
            }
            _ => result.push(component),
        }
    }
    result
}

fn existing_files(directory: &Utf8Path, file_names: &[&str]) -> Vec<Utf8PathBuf> {
    file_names
        .iter()
        .map(|it| directory.join("src").join(it))
        .filter(|it| it.is_file())
        .collect()
}

fn generated_files(directory: &Utf8Path, source_files: Vec<Utf8PathBuf>) -> GeneratedFilesHolder {
    let manifest = directory.join(CargoConstants::MANIFEST_FILE);
    if !manifest.is_file() {
        tracing::error!("Can't find the manifest file `{manifest}`");
    }
    GeneratedFilesHolder {
        manifest,
        source_files,
    }
}

/// Whether rustc failed because an artifact passed with `--extern` was removed.
fn has_missing_extern_location(output: &ProcessOutput) -> bool {
    const MESSAGE: &str = "extern location for";
    output.exit_code != 0 && (output.stdout.contains(MESSAGE) || output.stderr.contains(MESSAGE))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use semver::Version;

    use super::*;
    use crate::cargo::CfgOptions;
    use crate::project::workspace::cargo_workspace::tests::{lib, package, target};
    use crate::project::workspace::{CargoWorkspaceDataPackage, CargoWorkspaceDataTarget};
    use crate::toolchain::RsLocalToolchain;
    use crate::toolchain::impl_::RustChannel as Channel;
    use rustc_hash::FxHashSet;

    fn args(args: &[&str]) -> Vec<String> {
        args.iter().map(|it| it.to_string()).collect()
    }

    fn workspace_package(
        name: &str,
        targets: Vec<CargoWorkspaceDataTarget>,
    ) -> CargoWorkspaceDataPackage {
        CargoWorkspaceDataPackage {
            content_root_url: format!("/ws/{name}"),
            ..package(name, PackageOrigin::Workspace, targets, &[])
        }
    }

    fn with_required_features(
        target: CargoWorkspaceDataTarget,
        features: &[&str],
    ) -> CargoWorkspaceDataTarget {
        CargoWorkspaceDataTarget {
            required_features: args(features),
            ..target
        }
    }

    fn workspace() -> CargoWorkspace {
        let data = CargoWorkspaceData {
            packages: vec![
                workspace_package(
                    "foo",
                    vec![
                        lib("foo", "foo"),
                        with_required_features(target("foo", "main", TargetKind::Bin), &["a", "b"]),
                        with_required_features(target("foo", "it", TargetKind::Test), &["b", "c"]),
                    ],
                ),
                workspace_package("bar", vec![lib("bar", "bar")]),
                package(
                    "dep",
                    PackageOrigin::Dependency,
                    vec![lib("dep", "dep")],
                    &[],
                ),
            ],
            ..CargoWorkspaceData::default()
        };
        CargoWorkspace::deserialize(
            Utf8PathBuf::from("/ws/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        )
    }

    struct TestContext {
        project: CargoProjectInfo,
        use_offline: bool,
    }

    impl TestContext {
        fn new(use_offline: bool) -> TestContext {
            TestContext {
                project: CargoProjectInfo {
                    workspace: Some(workspace()),
                    rustc_version: Some(RustcVersion::new(
                        Version::new(1, 70, 0),
                        "x86_64-unknown-linux-gnu",
                        Channel::Stable,
                    )),
                },
                use_offline,
            }
        }
    }

    impl CargoProjectContext for TestContext {
        fn find_cargo_project(
            &self,
            _: &[String],
            _: Option<&Utf8Path>,
        ) -> Option<CargoProjectInfo> {
            Some(self.project.clone())
        }

        fn use_offline(&self) -> bool {
            self.use_offline
        }
    }

    fn toolchain() -> Arc<dyn RsToolchainBase> {
        Arc::new(RsLocalToolchain::new("/toolchain"))
    }

    fn command_args(command: &Command) -> Vec<&str> {
        command.get_args().map(|it| it.to_str().unwrap()).collect()
    }

    #[test]
    fn binary_crate() {
        assert_eq!(
            BinaryCrate::from("cargo-expand v1.0.16:"),
            Some(BinaryCrate {
                name: "cargo-expand".to_owned(),
                version: Some(Version::new(1, 0, 16)),
            })
        );
        let evcxr = BinaryCrate::from("evcxr_repl v0.14.0-alpha.11:").unwrap();
        assert_eq!(evcxr.version, Version::parse("0.14.0-alpha.11").ok());
        assert_eq!(
            BinaryCrate::from("wasm-pack v0.10.3 (/home/josh/dev/wasm-pack):")
                .unwrap()
                .name,
            "wasm-pack"
        );
        assert_eq!(BinaryCrate::from("    cargo-expand"), None);
        assert_eq!(BinaryCrate::from("foo 1.0.0"), None);
    }

    #[test]
    fn find_package_and_targets() {
        let workspace = workspace();
        let find = |arguments: &[&str], dir: Option<&str>| {
            find_cargo_package(Some(&workspace), &args(arguments), dir.map(Utf8Path::new))
                .map(|it| it.name().to_owned())
        };
        assert_eq!(find(&["--package", "bar"], None).as_deref(), Some("bar"));
        assert_eq!(find(&["--package", "dep"], None), None);
        assert_eq!(find(&[], Some("/ws/foo")).as_deref(), Some("foo"));
        assert_eq!(find(&[], Some("/ws")), None);
        assert_eq!(find_cargo_package(None, &[], None), None);

        let foo = workspace.find_package_by_name("foo", None).unwrap();
        let names = |arguments: &[&str]| -> Vec<String> {
            find_cargo_targets(&foo, &args(arguments))
                .iter()
                .map(|it| it.name().to_owned())
                .collect()
        };
        assert_eq!(names(&["--bin", "main"]), ["main"]);
        assert_eq!(names(&["--bin=main", "--test", "it"]), ["main", "it"]);
        assert_eq!(names(&["--lib"]), ["foo"]);
        assert!(names(&["--bin", "it"]).is_empty());
    }

    #[test]
    fn patch_args() {
        let context = TestContext::new(false);
        let command_line = CargoCommandLine::with_arguments(
            "run",
            "/ws",
            args(&["--package", "foo", "--bin", "main", "--", "arg"]),
        );
        let patched = Cargo::patch_args(&command_line, &context, true);
        assert_eq!(
            patched.additional_arguments,
            args(&[
                "--color=always",
                "--bin",
                "main",
                "--manifest-path",
                "/ws/foo/Cargo.toml",
                "--features=a,b",
                "--",
                "arg"
            ])
        );

        let command_line = CargoCommandLine {
            all_features: true,
            ..CargoCommandLine::with_arguments(
                "test",
                "/ws/foo",
                args(&["--bin", "main", "--test", "it", "--color", "never"]),
            )
        };
        let patched = Cargo::patch_args(&command_line, &context, true);
        assert_eq!(
            patched.additional_arguments,
            args(&[
                "--bin",
                "main",
                "--test",
                "it",
                "--color",
                "never",
                "--all-features",
                "--features=a,b,c"
            ])
        );

        let command_line = CargoCommandLine {
            required_features: false,
            ..CargoCommandLine::with_arguments("build", "/ws/foo", args(&["--bin", "main"]))
        };
        let patched = Cargo::patch_args(&command_line, &context, false);
        assert_eq!(patched, command_line);

        let command_line = CargoCommandLine::with_arguments("fmt", "/ws", args(&["--all"]));
        assert_eq!(
            Cargo::patch_args(&command_line, &context, true),
            command_line
        );
    }

    #[test]
    fn general_command_line() {
        let cargo = toolchain().cargo();
        let command_line = CargoCommandLine {
            channel: Channel::Nightly,
            environment_variables: EnvironmentVariablesData::create(
                IndexMap::from([("FOO".to_owned(), "bar".to_owned())]),
                true,
            ),
            ..CargoCommandLine::with_arguments("check", "/ws/foo", args(&["--lib"]))
        };

        let command = cargo.to_general_command_line(&TestContext::new(true), &command_line);
        assert_eq!(command.get_program(), OsStr::new("/toolchain/cargo"));
        assert_eq!(
            command_args(&command),
            ["+nightly", "--offline", "check", "--lib"]
        );
        assert_eq!(
            command.get_current_dir(),
            Some(Utf8Path::new("/ws/foo").as_std_path())
        );
        let envs: FxHashMap<_, _> = command
            .get_envs()
            .map(|(key, value)| (key.to_str().unwrap(), value.and_then(OsStr::to_str)))
            .collect();
        assert_eq!(envs["FOO"], Some("bar"));
        assert_eq!(envs["TERM"], Some("ansi"));
        assert_eq!(envs["RUST_BACKTRACE"], Some("short"));
        assert_eq!(envs["RUSTC"], Some("/toolchain/rustc"));

        let command_line = CargoCommandLine {
            toolchain: Some("1.70".to_owned()),
            ..CargoCommandLine::with_arguments("build", "/ws", Vec::new())
        };
        let command = cargo.to_colored_command_line(&NoCargoProjectContext, &command_line);
        assert_eq!(command_args(&command), ["+1.70", "build", "--color=always"]);
    }

    #[test]
    fn common_patch() {
        let patch = Cargo::get_cargo_common_patch(Arc::new(NoCargoProjectContext));
        let patched = patch(CargoCommandLine::with_arguments("run", "/ws", Vec::new()));
        assert_eq!(patched.additional_arguments, ["--color=always"]);
    }

    #[test]
    fn cargo_or_wrapper() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap();
        fs::write(dir.join(CargoConstants::XARGO_MANIFEST_FILE), "").unwrap();
        let toolchain = toolchain();
        // `xargo` is not installed
        assert_eq!(
            toolchain.cargo_or_wrapper(Some(dir)).executable(),
            "/toolchain/cargo"
        );
        assert_eq!(
            toolchain.cargo_or_wrapper(None).executable(),
            "/toolchain/cargo"
        );
    }

    #[test]
    fn cargo_config() {
        let output = r#"
            build.target = ["x86_64-unknown-linux-gnu", "custom.json"]
            env.FOO = "foo"
            env.BAR = { value = "bar", force = true, relative = true }
            env.BAZ = 1
        "#;
        let config = parse_cargo_config(output, Utf8Path::new("/project")).unwrap();
        assert_eq!(
            config.build_targets,
            ["x86_64-unknown-linux-gnu", "/project/custom.json"]
        );
        assert_eq!(config.env.len(), 2);
        assert_eq!(config.env["FOO"], EnvValue::new("foo"));
        assert_eq!(
            config.env["BAR"],
            EnvValue {
                value: "bar".to_owned(),
                is_forced: true,
                is_relative: true,
            }
        );

        let config = parse_cargo_config("build.target = \"wasm32\"", Utf8Path::new("/p")).unwrap();
        assert_eq!(config.build_targets, ["wasm32"]);
        assert!(config.env.is_empty());

        let output = r#"
            build.target = "thumbv8m.main-none-eabihf"
            build.rustflags = "--cfg host_build"
            target."thumbv8m.main-none-eabihf".runner = ["probe-rs", "run"]
            target."thumbv8m.main-none-eabihf".rustflags = ["-C", "target-cpu=cortex-m55"]
        "#;
        let config = parse_cargo_config(output, Utf8Path::new("/p")).unwrap();
        assert_eq!(config.build_rustflags, ["--cfg", "host_build"]);
        assert_eq!(
            config.target_rustflags["thumbv8m.main-none-eabihf"],
            ["-C", "target-cpu=cortex-m55"]
        );

        assert!(parse_cargo_config("[", Utf8Path::new("/p")).is_err());
        assert!(parse_cargo_config("env.FOO = { force = true }", Utf8Path::new("/p")).is_err());
    }

    #[test]
    fn check_args() {
        let workspace = workspace();
        let main = workspace
            .find_package_by_name("foo", None)
            .unwrap()
            .targets()
            .find(|it| it.name() == "main")
            .unwrap();
        let args = CargoCheckArgs::for_target(
            &main,
            ExternalLinter::Clippy,
            "--release",
            Channel::Default,
            BTreeMap::new(),
        );
        assert_eq!(args.cargo_project_directory, "/ws");
        assert_eq!(args, args.clone());
        assert!(matches!(
            args.kind,
            CargoCheckArgsKind::SpecificTarget { .. }
        ));

        let args = CargoCheckArgs::for_cargo_project(
            Utf8Path::new("/ws"),
            true,
            ExternalLinter::CargoCheck,
            "",
            Channel::Beta,
            BTreeMap::new(),
        );
        assert_eq!(
            args.kind,
            CargoCheckArgsKind::FullWorkspace { all_targets: true }
        );
    }

    fn featured_workspace(cfg_options: CfgOptions, build_targets: &[&str]) -> CargoWorkspace {
        let foo = CargoWorkspaceDataPackage {
            content_root_url: "/ws/foo".to_owned(),
            enabled_features: ["default", "a"].map(str::to_owned).into_iter().collect(),
            ..package(
                "foo",
                PackageOrigin::Workspace,
                vec![lib("foo", "foo")],
                &[("default", &["a"]), ("a", &[]), ("b", &[])],
            )
        };
        let bar = CargoWorkspaceDataPackage {
            content_root_url: "/ws/bar".to_owned(),
            ..package(
                "bar",
                PackageOrigin::Workspace,
                vec![lib("bar", "bar")],
                &[],
            )
        };
        let data = CargoWorkspaceData {
            packages: vec![foo, bar],
            ..CargoWorkspaceData::default()
        };
        CargoWorkspace::deserialize(
            Utf8PathBuf::from("/ws/Cargo.toml"),
            &data,
            cfg_options,
            CargoConfig {
                build_targets: args(build_targets),
                ..CargoConfig::default()
            },
        )
        .with_feature_activation(FeatureActivation::All)
        .with_disabled_features(&FxHashMap::default())
    }

    #[test]
    fn check_feature_arguments() {
        let workspace = featured_workspace(CfgOptions::default(), &[]);
        let foo = workspace.find_package_by_name("foo", None).unwrap();
        // Rover enables all the features of workspace members, Cargo only the default ones
        assert_eq!(
            feature_arguments([foo.clone()], false),
            ["--no-default-features", "--features", "a,b,default"]
        );
        assert_eq!(
            feature_arguments(workspace.packages(), true),
            [
                "--no-default-features",
                "--features",
                "foo/a,foo/b,foo/default"
            ]
        );

        let disabled =
            FxHashMap::from_iter([(foo.root_directory(), FxHashSet::from_iter(["b".to_owned()]))]);
        let workspace = workspace.with_disabled_features(&disabled);
        assert!(feature_arguments(workspace.packages(), true).is_empty());
        let foo = workspace.find_package_by_name("foo", None).unwrap();
        assert!(feature_arguments([foo], false).is_empty());

        let disabled = FxHashMap::from_iter([(
            workspace
                .find_package_by_name("foo", None)
                .unwrap()
                .root_directory(),
            FxHashSet::from_iter(["default".to_owned(), "a".to_owned(), "b".to_owned()]),
        )]);
        let workspace = workspace.with_disabled_features(&disabled);
        assert_eq!(
            feature_arguments(workspace.packages(), true),
            ["--no-default-features"]
        );
    }

    #[test]
    fn test_harness_support() {
        assert!(supports_test_harness(&featured_workspace(
            CfgOptions::parse(&["unix", "target_os=\"linux\""]),
            &["x86_64-unknown-linux-gnu"],
        )));
        assert!(!supports_test_harness(&featured_workspace(
            CfgOptions::parse(&["target_os=\"none\""]),
            &[],
        )));
        assert!(!supports_test_harness(&featured_workspace(
            CfgOptions::default(),
            &["thumbv7em-none-eabihf"],
        )));
        assert!(!supports_test_harness(&featured_workspace(
            CfgOptions::default(),
            &["/ws/kernel.json"],
        )));
    }

    #[test]
    fn test_harness_failures() {
        fn output(code: &str, message: &str) -> ProcessOutput {
            let message = serde_json::json!({
                "reason": "compiler-message",
                "package_id": "kernel 0.1.0",
                "target": { "kind": ["lib"], "crate_types": ["lib"], "name": "kernel", "src_path": "/ws/src/lib.rs" },
                "message": {
                    "message": message,
                    "code": { "code": code, "explanation": null },
                    "level": "error",
                    "spans": [],
                    "children": [],
                    "rendered": null,
                },
            });
            ProcessOutput {
                stdout: format!("{message}\n"),
                ..ProcessOutput::default()
            }
        }
        assert!(is_test_harness_failure(&output(
            "E0463",
            "can't find crate for `test`"
        )));
        assert!(is_test_harness_failure(&output(
            "E0152",
            "found duplicate lang item `panic_impl`"
        )));
        assert!(!is_test_harness_failure(&output(
            "E0463",
            "can't find crate for `serde`"
        )));
        assert!(!is_test_harness_failure(&output(
            "E0308",
            "mismatched types"
        )));
    }

    #[test]
    fn normalize_paths() {
        assert_eq!(normalize(Utf8Path::new("/a/./b/../c")), "/a/c");
        assert_eq!(normalize(Utf8Path::new("a/../../b")), "../b");
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_project_directory() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap();
        let target = dir.join("target");
        let source = dir.join("source");
        fs::create_dir(&target).unwrap();
        std::os::unix::fs::symlink(&target, &source).unwrap();

        let metadata: CargoMetadataProject = serde_json::from_value(serde_json::json!({
            "packages": [],
            "resolve": { "nodes": [] },
            "version": 1,
            "workspace_members": [],
            "workspace_root": target.as_str(),
        }))
        .unwrap();
        let (project, messages) = replace_paths_symlink_if_needed(metadata.clone(), None, &source);
        assert_eq!(project.workspace_root, source.as_str());
        assert!(messages.is_none());

        let (project, _) = replace_paths_symlink_if_needed(metadata, None, &dir.join("other"));
        assert_eq!(project.workspace_root, target.as_str());
    }
}

#[cfg(all(test, unix))]
mod process_tests {
    use rover_base::notifications::RecordingNotificationSink;

    use super::*;
    use crate::toolchain::rs_local_toolchain::tests::FakeToolchain;

    #[test]
    fn queries() {
        let fake = FakeToolchain::new();
        let cargo = fake.toolchain.cargo();
        let owner = CancellationToken::never();
        let context = NoCargoProjectContext;
        let dir = fake.path();

        assert!(cargo.check_support_for_build_check_all_targets());
        assert!(cargo.check_need_install_cargo_generate());
        assert!(!cargo.check_binary_crate_is_not_installed("cargo-expand", None));
        assert!(
            !cargo
                .check_binary_crate_is_not_installed("cargo-expand", Some(&Version::new(1, 0, 0)))
        );
        assert!(
            cargo.check_binary_crate_is_not_installed("cargo-expand", Some(&Version::new(2, 0, 0)))
        );

        let metadata = cargo
            .fetch_metadata(
                &context,
                &owner,
                dir,
                &["x86_64-unknown-linux-gnu".to_owned()],
                None,
                &EnvironmentVariablesData::default(),
                None,
            )
            .unwrap();
        assert_eq!(
            metadata.workspace_root,
            fs::canonicalize(dir).unwrap().to_str().unwrap()
        );

        fs::write(dir.join("build.rs"), "").unwrap();
        let description = cargo
            .full_project_description(&context, &owner, dir, &[], None, &|_| None)
            .unwrap();
        // Build scripts are evaluated by `cargo check`, which fails here
        assert!(is_feature_enabled(RsExperiments::EVALUATE_BUILD_SCRIPTS));
        assert_eq!(
            description.status,
            ProjectDescriptionStatus::BuildScriptEvaluationError
        );
        assert_eq!(
            description.build_script_failures,
            [format!(
                "error: failed to run custom build command for `foo v0.1.0 ({dir})`\n\n\
                 Caused by:\n  process did not exit successfully (exit status: 1)\n  \
                 --- stderr\n  libfoo not found"
            )]
        );
        fs::remove_file(dir.join("build.rs")).unwrap();
        assert!(description.workspace_data.packages.is_empty());

        let config = cargo.get_config(&owner, dir).unwrap();
        assert_eq!(config.build_targets, ["wasm32-unknown-unknown"]);
        assert_eq!(config.env["FOO"], EnvValue::new("bar"));

        let cfg_options = cargo.get_cfg_option(&owner, Some(dir)).unwrap();
        assert_eq!(cfg_options, CfgOptions::parse(&["unix", "feature=\"foo\""]));

        let stdlib_cargo = StdlibCargoInProject {
            cargo: &cargo,
            context: &context,
            owner: &owner,
        };
        assert!(
            stdlib_cargo
                .fetch_metadata(dir, &[], None, &[("A", "b")], false)
                .is_ok()
        );
        assert!(
            stdlib_cargo
                .vendor_dependencies(dir, dir, None, &[])
                .is_err()
        );
    }

    #[test]
    fn build_scripts_evaluation() {
        let fake = FakeToolchain::new();
        let cargo = fake.toolchain.cargo();
        let owner = CancellationToken::never();
        let dir = fake.path();
        let check_args = || {
            let args = fs::read_to_string(dir.join("check-args")).unwrap_or_default();
            fs::remove_file(dir.join("check-args")).ok();
            args
        };
        let version = |semver: &str| {
            RustcVersion::new(
                semver.parse().unwrap(),
                "x86_64-unknown-linux-gnu",
                RustChannel::Stable,
            )
        };
        let evaluate = |rustc_version: Option<&RustcVersion>| {
            cargo
                .full_project_description(
                    &NoCargoProjectContext,
                    &owner,
                    dir,
                    &[],
                    rustc_version,
                    &|_| None,
                )
                .unwrap()
        };

        // `--keep-going` is stable since 1.74
        let description = evaluate(Some(&version("1.74.0")));
        assert_eq!(description.status, ProjectDescriptionStatus::Ok);
        assert!(description.build_script_failures.is_empty());
        let args = check_args();
        // The fake `rustc` is 1.70, so the toolchain of the analysed version is requested
        assert!(args.starts_with(" +1.74.0 check "), "{args}");
        assert!(args.contains("--keep-going") && !args.contains("unstable-options"));

        // A version known to be the one of the toolchain is not checked again
        cargo
            .full_project_description_with(
                &NoCargoProjectContext,
                &owner,
                dir,
                &[],
                Some(&version("1.74.0")),
                BuildScriptsOptions {
                    feature_activation: FeatureActivation::CargoDefault,
                    rustc_version_is_current: true,
                },
                &|_| None,
            )
            .unwrap();
        let args = check_args();
        assert!(args.starts_with(" check "), "{args}");

        evaluate(Some(&version("1.70.0")));
        let args = check_args();
        assert!(args.starts_with("1 check "), "{args}");
        assert!(args.contains("-Z unstable-options --keep-going"));

        // `build-std` needs an explicit target with older Cargo versions
        fs::create_dir_all(dir.join(".cargo")).unwrap();
        fs::write(
            dir.join(".cargo/config.toml"),
            "[unstable]\nbuild-std = [\"core\"]\n",
        )
        .unwrap();
        let description = evaluate(Some(&version("1.74.0")));
        assert_eq!(description.status, ProjectDescriptionStatus::Ok);
        let args: Vec<String> = check_args().lines().map(str::to_owned).collect();
        assert_eq!(args.len(), 2);
        assert!(args[1].ends_with("--target x86_64-unknown-linux-gnu"));
        fs::remove_dir_all(dir.join(".cargo")).unwrap();
    }

    #[test]
    fn build_script_failures() {
        let compiler_error = serde_json::json!({
            "reason": "compiler-message",
            "package_id": "foo 0.1.0",
            "target": {"kind": ["custom-build"], "name": "build-script-build"},
            "message": {"level": "error", "rendered": "error[E0425]: cannot find value `x`\n"}
        });
        assert_eq!(
            build_script_compilation_error(&compiler_error).as_deref(),
            Some("error[E0425]: cannot find value `x`")
        );
        let lib_error = serde_json::json!({
            "reason": "compiler-message",
            "target": {"kind": ["lib"]},
            "message": {"level": "error", "rendered": "error"}
        });
        assert_eq!(build_script_compilation_error(&lib_error), None);

        let stderr = "   Compiling foo v0.1.0
error: failed to run custom build command for `foo v0.1.0`

Caused by:
  --- stderr
  boom
error: failed to run custom build command for `bar v0.1.0`
warning: build failed, waiting for other jobs to finish...
";
        assert_eq!(
            build_script_run_failures(stderr),
            [
                "error: failed to run custom build command for `foo v0.1.0`\n\nCaused by:\n  --- stderr\n  boom",
                "error: failed to run custom build command for `bar v0.1.0`",
            ]
        );
        assert!(build_script_run_failures("error: could not compile `foo`").is_empty());
    }

    #[test]
    fn check_project() {
        let fake = FakeToolchain::new();
        let cargo = fake.toolchain.cargo();
        let sink = RecordingNotificationSink::default();
        let args = CargoCheckArgs::for_cargo_project(
            fake.path(),
            true,
            ExternalLinter::Clippy,
            "--release \"a b\"",
            RustChannel::Default,
            BTreeMap::new(),
        );
        let output = cargo
            .check_project(
                &NoCargoProjectContext,
                &CancellationToken::never(),
                &args,
                &sink,
            )
            .unwrap();
        // Clippy is not installed, so `cargo check` is used
        assert_eq!(
            output.stdout,
            "check --message-format=json --all --all-targets --release a b\n"
        );
        assert_eq!(output.exit_code, 101);
        assert_eq!(sink.take().len(), 1);
    }

    /// Replaces the fake `cargo` of `fake` with `script`, and removes `rustup`.
    fn without_rustup(fake: &FakeToolchain, script: &str) {
        use std::os::unix::fs::PermissionsExt;

        let bin = fake.bin();
        fs::remove_file(bin.join("rustup")).unwrap();
        for (name, script) in [("cargo", script), ("cargo-clippy", "#!/bin/sh\n")] {
            fs::write(bin.join(name), script).unwrap();
            fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn check_project_with_clippy_without_rustup() {
        let fake = FakeToolchain::new();
        without_rustup(
            &fake,
            r#"#!/bin/sh
case "$*" in
"help check")
    echo '      --all-targets         Check all targets' ;;
*)
    echo "$* backtrace=${RUST_BACKTRACE-unset}" ;;
esac
"#,
        );
        let cargo = fake.toolchain.cargo();
        let sink = RecordingNotificationSink::default();
        let args = CargoCheckArgs::for_cargo_project(
            fake.path(),
            true,
            ExternalLinter::Clippy,
            "",
            RustChannel::Nightly,
            BTreeMap::new(),
        );
        let output = cargo
            .check_project(
                &NoCargoProjectContext,
                &CancellationToken::never(),
                &args,
                &sink,
            )
            .unwrap();
        // No `+nightly`, which only the `rustup` proxy understands
        assert_eq!(
            output.stdout,
            "clippy --message-format=json --all --all-targets backtrace=unset\n"
        );
        assert!(sink.take().is_empty());
    }

    #[test]
    fn check_project_without_test_harness() {
        let fake = FakeToolchain::new();
        without_rustup(
            &fake,
            r#"#!/bin/sh
case "$*" in
"help check")
    echo '      --all-targets         Check all targets' ;;
*--all-targets*)
    echo '{"reason":"compiler-message","package_id":"kernel 0.1.0","target":{"kind":["lib"],"crate_types":["lib"],"name":"kernel","src_path":"/kernel/src/lib.rs"},"message":{"message":"can'"'"'t find crate for `test`","code":{"code":"E0463","explanation":null},"level":"error","spans":[],"children":[],"rendered":null}}'
    exit 101 ;;
*)
    echo "$*" ;;
esac
"#,
        );
        let cargo = fake.toolchain.cargo();
        let args = CargoCheckArgs::for_cargo_project(
            fake.path(),
            true,
            ExternalLinter::CargoCheck,
            "",
            RustChannel::Default,
            BTreeMap::new(),
        );
        let output = cargo
            .check_project(
                &NoCargoProjectContext,
                &CancellationToken::never(),
                &args,
                &RecordingNotificationSink::default(),
            )
            .unwrap();
        assert_eq!(output.stdout, "check --message-format=json --all\n");
    }

    #[test]
    fn check_need_install_binary_crates() {
        let fake = FakeToolchain::new();
        let sink = RecordingNotificationSink::default();
        assert!(!Cargo::check_need_install_cargo_expand(
            Some(&fake.toolchain),
            &sink
        ));
        assert!(sink.take().is_empty());

        assert!(Cargo::check_need_install_grcov(
            Some(&fake.toolchain),
            &sink
        ));
        let notifications = sink.take();
        assert_eq!(
            notifications[0].title,
            "<code>grcov</code> is not installed"
        );
        assert_eq!(notifications[0].content, "Need at least grcov 0.7.0");

        assert!(!Cargo::check_need_install_evcxr(None, &sink));
    }
}
