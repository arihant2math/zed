//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/tools/Rustfmt.kt

use std::process::Command;
use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::cancel::CancellationToken;
use rover_base::notifications::{Notification, NotificationSeverity, NotificationSink};
use rover_base::openapiext::{
    CommandLineExt, ProcessOutput, RsProcessExecutionException, RsProcessResult, is_unit_test_mode,
};
use rover_base::vfs::VfsPath;

use crate::project::workspace::Edition;
use crate::toolchain::impl_::RustcVersion;
use crate::toolchain::{CargoCommandLine, EnvironmentVariablesData, RsToolchainBase, RustChannel};
use crate::util::ParametersListUtil;

use super::{CargoExt, CargoProjectContext, RsTool};

pub trait RustfmtExt {
    fn rustfmt(&self) -> Rustfmt;
}

impl RustfmtExt for Arc<dyn RsToolchainBase> {
    fn rustfmt(&self) -> Rustfmt {
        Rustfmt::new(self.clone())
    }
}

/// The user settings rustfmt is run with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RustfmtArgs {
    /// Additional command line arguments; a leading `+toolchain` selects the toolchain.
    pub additional_arguments: String,
    pub channel: RustChannel,
    pub envs: IndexMap<String, String>,
}

/// The Cargo project a file being formatted belongs to.
#[derive(Debug, Clone, Copy)]
pub struct RustfmtProject<'a> {
    pub working_directory: &'a Utf8Path,
    pub rustc_version: Option<&'a RustcVersion>,
}

#[derive(Debug, Clone)]
pub struct Rustfmt {
    toolchain: Arc<dyn RsToolchainBase>,
    executable: Utf8PathBuf,
}

impl RsTool for Rustfmt {
    fn toolchain(&self) -> &Arc<dyn RsToolchainBase> {
        &self.toolchain
    }

    fn executable(&self) -> &Utf8Path {
        &self.executable
    }
}

impl Rustfmt {
    pub const NAME: &str = "rustfmt";

    const CONFIG_FILES: [&str; 2] = ["rustfmt.toml", ".rustfmt.toml"];

    pub fn new(toolchain: Arc<dyn RsToolchainBase>) -> Rustfmt {
        let executable = toolchain.path_to_executable(Rustfmt::NAME);
        Rustfmt {
            toolchain,
            executable,
        }
    }

    /// The text of the file at `path` formatted by rustfmt, or `None` if the file can't be
    /// formatted. Failures are reported to `notifications`.
    pub fn reformat_document_text_or_null(
        &self,
        cargo_project: RustfmtProject<'_>,
        settings: &RustfmtArgs,
        edition: Edition,
        path: &VfsPath,
        text: &str,
        notifications: &dyn NotificationSink,
    ) -> Option<String> {
        let output =
            match self.reformat_text_document(cargo_project, settings, edition, path, text)? {
                Ok(output) => output,
                Err(error) => {
                    show_rustfmt_error(&error, notifications);
                    if is_unit_test_mode() {
                        panic!("rustfmt failed: {error}");
                    }
                    return None;
                }
            };
        Some(output.stdout).filter(|it| !it.is_empty())
    }

    pub fn reformat_text_document(
        &self,
        cargo_project: RustfmtProject<'_>,
        settings: &RustfmtArgs,
        edition: Edition,
        path: &VfsPath,
        text: &str,
    ) -> Option<RsProcessResult<ProcessOutput>> {
        let mut command_line = self.create_command_line(cargo_project, settings, edition, path)?;
        Some(command_line.execute(
            &CancellationToken::never(),
            Some(text.as_bytes()),
            None,
            None,
        ))
    }

    /// The command formatting the text of the file at `path` given on stdin, or `None` if it
    /// isn't a Rust file.
    pub fn create_command_line(
        &self,
        cargo_project: RustfmtProject<'_>,
        settings: &RustfmtArgs,
        edition: Edition,
        path: &VfsPath,
    ) -> Option<Command> {
        if path.extension() != Some("rs") {
            return None;
        }
        let local_path = path.as_local();
        if local_path.is_some_and(|it| !it.is_file()) {
            return None;
        }

        let arguments = ParametersListUtil::parse(&settings.additional_arguments);
        let mut clean_arguments = Vec::new();

        let toolchain = arguments.first().filter(|it| it.starts_with('+'));
        if settings.channel != RustChannel::Default {
            clean_arguments.push(format!("+{}", settings.channel));
        } else if let Some(toolchain) = toolchain {
            clean_arguments.push(toolchain.clone());
        }

        let mut idx = usize::from(toolchain.is_some());
        while idx < arguments.len() {
            let arg = &arguments[idx];
            if arg == "--emit" {
                idx += 2;
            } else if arg.starts_with("--emit") {
                idx += 1;
            } else {
                clean_arguments.push(arg.clone());
                idx += 1;
            }
        }
        clean_arguments.push("--emit=stdout".to_owned());

        add_argument(&mut clean_arguments, "config-path", || {
            let directory = local_path?.parent()?;
            find_config_path_recursively(directory, cargo_project.working_directory)
                .map(Utf8PathBuf::into_string)
        });

        add_argument(&mut clean_arguments, "edition", || {
            cargo_project.rustc_version?;
            Some(edition.presentation().to_owned())
        });

        Some(self.create_base_command_line(
            clean_arguments,
            Some(cargo_project.working_directory),
            &settings.envs,
        ))
    }

    /// Runs `cargo fmt --all` for the Cargo project in `working_directory`.
    pub fn reformat_cargo_project(
        &self,
        context: &dyn CargoProjectContext,
        working_directory: &Utf8Path,
        settings: &RustfmtArgs,
        owner: &CancellationToken,
        notifications: &dyn NotificationSink,
    ) -> RsProcessResult<()> {
        let mut arguments = ParametersListUtil::parse(&settings.additional_arguments);
        let toolchain = if arguments.first().is_some_and(|it| it.starts_with('+')) {
            Some(arguments.remove(0))
        } else {
            None
        };
        let mut additional_arguments = vec!["--all".to_owned(), "--".to_owned()];
        additional_arguments.extend(arguments);
        let command_line = CargoCommandLine::for_project(
            working_directory,
            "fmt",
            additional_arguments,
            false,
            toolchain,
            settings.channel,
            EnvironmentVariablesData::create(settings.envs.clone(), true),
        );

        self.toolchain
            .cargo_or_wrapper(Some(working_directory))
            .to_general_command_line(context, &command_line)
            .execute(owner, None, None, None)
            .map(|_| ())
            .inspect_err(|error| show_rustfmt_error(error, notifications))
    }
}

fn add_argument(
    arguments: &mut Vec<String>,
    flag_name: &str,
    value: impl FnOnce() -> Option<String>,
) {
    let flag = format!("--{flag_name}");
    if arguments.iter().any(|it| it.starts_with(&flag)) {
        return;
    }
    if let Some(flag_value) = value() {
        arguments.push(format!("{flag}={flag_value}"));
    }
}

/// The closest directory containing a rustfmt config, starting from `directory` and going up,
/// but staying strictly inside `stop_at`.
fn find_config_path_recursively(directory: &Utf8Path, stop_at: &Utf8Path) -> Option<Utf8PathBuf> {
    directory
        .ancestors()
        .take_while(|it| it.starts_with(stop_at) && *it != stop_at)
        .find(|it| {
            Rustfmt::CONFIG_FILES
                .iter()
                .any(|name| it.join(name).exists())
        })
        .map(Utf8Path::to_owned)
}

fn show_rustfmt_error(error: &RsProcessExecutionException, notifications: &dyn NotificationSink) {
    let message = error.to_string();
    let message = message.trim_end_matches('\n');
    if !message.is_empty() {
        notifications.notify(
            Notification::new(
                RsBundle::message("notification.title.rustfmt", &[]),
                message,
                NotificationSeverity::Error,
            )
            .with_action(
                "RustfmtEditSettingsAction",
                RsBundle::message("action.show.settings.text", &[]),
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;

    use semver::Version;

    use super::*;
    use crate::toolchain::RsLocalToolchain;

    fn args(command: &Command) -> Vec<&str> {
        command.get_args().map(|it| it.to_str().unwrap()).collect()
    }

    #[test]
    fn command_line() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap();
        fs::create_dir_all(dir.join("src/nested")).unwrap();
        fs::write(dir.join("src/rustfmt.toml"), "").unwrap();
        fs::write(dir.join("src/nested/main.rs"), "fn main() {}").unwrap();
        fs::write(dir.join("src/nested/notes.txt"), "").unwrap();

        let toolchain: Arc<dyn RsToolchainBase> = Arc::new(RsLocalToolchain::new("/toolchain"));
        let rustfmt = toolchain.rustfmt();
        let version = RustcVersion::new(Version::new(1, 70, 0), "x86_64", RustChannel::Stable);
        let project = RustfmtProject {
            working_directory: dir,
            rustc_version: Some(&version),
        };
        let settings = RustfmtArgs {
            additional_arguments: "+nightly --emit files --emit=stdout --check".to_owned(),
            channel: RustChannel::Default,
            envs: IndexMap::from([("FOO".to_owned(), "bar".to_owned())]),
        };
        let file = VfsPath::new_local(dir.join("src/nested/main.rs"));

        let command = rustfmt
            .create_command_line(project, &settings, Edition::Edition2021, &file)
            .unwrap();
        assert_eq!(command.get_program(), OsStr::new("/toolchain/rustfmt"));
        let config_path = format!("--config-path={}", dir.join("src"));
        assert_eq!(
            args(&command),
            [
                "+nightly",
                "--check",
                "--emit=stdout",
                &config_path,
                "--edition=2021"
            ]
        );
        assert_eq!(command.get_current_dir(), Some(dir.as_std_path()));
        assert!(command.get_envs().any(|(key, _)| key == "FOO"));

        let settings = RustfmtArgs {
            additional_arguments: "+nightly --edition=2015".to_owned(),
            channel: RustChannel::Beta,
            envs: IndexMap::new(),
        };
        let without_version = RustfmtProject {
            working_directory: &dir.join("src"),
            rustc_version: None,
        };
        let command = rustfmt
            .create_command_line(without_version, &settings, Edition::Edition2021, &file)
            .unwrap();
        assert_eq!(args(&command), ["+beta", "--edition=2015", "--emit=stdout"]);

        let not_rust = VfsPath::new_local(dir.join("src/nested/notes.txt"));
        assert!(
            rustfmt
                .create_command_line(project, &settings, Edition::Edition2021, &not_rust)
                .is_none()
        );
    }

    #[test]
    fn config_path() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap();
        fs::create_dir_all(dir.join("a/b/c")).unwrap();
        fs::write(dir.join(".rustfmt.toml"), "").unwrap();
        fs::write(dir.join("a/rustfmt.toml"), "").unwrap();

        assert_eq!(
            find_config_path_recursively(&dir.join("a/b/c"), dir),
            Some(dir.join("a"))
        );
        assert_eq!(
            find_config_path_recursively(&dir.join("a/b/c"), &dir.join("a")),
            None
        );
        assert_eq!(find_config_path_recursively(dir, dir), None);
    }
}
