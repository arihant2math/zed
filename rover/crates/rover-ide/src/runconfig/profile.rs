//! Cargo build profiles: the built-in ones, the custom `[profile.<name>]` tables of the workspace
//! manifest, and the `--profile` option of the commands run for them.

use camino::Utf8PathBuf;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::toolchain::CargoCommandLine;
use rover_cargo::util::split_on_double_dash;
use rover_db::RoverDb;

/// The profiles every Cargo workspace has.
pub const BUILTIN_PROFILES: [&str; 4] = ["dev", "release", "test", "bench"];

/// The built-in Cargo subcommands accepting `--profile`. Custom subcommands (`cargo nextest`,
/// `cargo watch`, ...) and the remaining built-in ones reject or misinterpret it.
const PROFILE_COMMANDS: [&str; 11] = [
    "bench", "build", "check", "clippy", "doc", "fix", "install", "run", "rustc", "rustdoc", "test",
];

/// A profile Cargo can build with.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoProfile {
    pub name: String,
    /// The profile the custom profile inherits from, `None` for the built-in ones.
    pub inherits: Option<String>,
}

impl CargoProfile {
    pub fn is_builtin(&self) -> bool {
        BUILTIN_PROFILES.contains(&self.name.as_str())
    }
}

/// Whether `cargo <command>` accepts `--profile`.
pub fn supports_profile_option(command: &str) -> bool {
    PROFILE_COMMANDS.contains(&command)
}

/// The built-in profiles followed by the custom ones of `manifest`, the text of a workspace
/// root `Cargo.toml`. Settings of built-in profiles (`[profile.release]`) don't add profiles.
pub fn manifest_profiles(manifest: &str) -> Vec<CargoProfile> {
    let mut profiles: Vec<CargoProfile> = BUILTIN_PROFILES
        .iter()
        .map(|name| CargoProfile {
            name: (*name).to_owned(),
            inherits: None,
        })
        .collect();
    let Ok(document) = manifest.parse::<toml_edit::DocumentMut>() else {
        return profiles;
    };
    let Some(table) = document.get("profile").and_then(|it| it.as_table_like()) else {
        return profiles;
    };
    for (name, profile) in table.iter() {
        if BUILTIN_PROFILES.contains(&name) {
            continue;
        }
        let inherits = profile
            .as_table_like()
            .and_then(|it| it.get("inherits"))
            .and_then(|it| it.as_str())
            .map(str::to_owned);
        profiles.push(CargoProfile {
            name: name.to_owned(),
            inherits,
        });
    }
    profiles
}

/// The profiles of the workspace of `cargo_project`.
pub fn cargo_profiles(db: &RoverDb, cargo_project: &CargoProject) -> Vec<CargoProfile> {
    let manifest = cargo_project
        .workspace_root_dir()
        .and_then(|dir| Some(Utf8PathBuf::from(dir.as_local()?).join("Cargo.toml")))
        .unwrap_or_else(|| cargo_project.manifest().to_owned());
    let text = db
        .vfs()
        .find_file(&VfsPath::new_local(&manifest))
        .and_then(|file| db.file_text(file.file_id()))
        .map(|text| text.to_string())
        .or_else(|| std::fs::read_to_string(&manifest).ok())
        .unwrap_or_default();
    manifest_profiles(&text)
}

/// `command_line` building with `profile`: the profile options it has are replaced by
/// `--profile <profile>`. Commands not supporting `--profile` are left as is.
pub fn with_profile(command_line: CargoCommandLine, profile: &str) -> CargoCommandLine {
    if !supports_profile_option(&command_line.command) {
        return command_line;
    }
    let (pre, post) = split_on_double_dash(&command_line.additional_arguments);
    let has_double_dash = command_line
        .additional_arguments
        .iter()
        .any(|it| it == "--");
    let mut arguments = without_profile_options(&pre);
    arguments.push("--profile".to_owned());
    arguments.push(profile.to_owned());
    if has_double_dash {
        arguments.push("--".to_owned());
        arguments.extend(post);
    }
    CargoCommandLine {
        additional_arguments: arguments,
        ..command_line
    }
}

/// The profile `arguments` (the Cargo options of a command, before `--`) select explicitly.
pub fn selected_profile(arguments: &[String]) -> Option<String> {
    let mut selected = None;
    let mut iter = arguments.iter().take_while(|it| *it != "--");
    while let Some(argument) = iter.next() {
        if argument == "--release" || argument == "-r" {
            selected = Some("release".to_owned());
        } else if argument == "--profile" {
            selected = iter.next().cloned();
        } else if let Some(profile) = argument.strip_prefix("--profile=") {
            selected = Some(profile.to_owned());
        }
    }
    selected
}

fn without_profile_options(arguments: &[String]) -> Vec<String> {
    let mut result = Vec::with_capacity(arguments.len());
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--release" | "-r" => {}
            "--profile" => {
                iter.next();
            }
            _ if argument.starts_with("--profile=") => {}
            _ => result.push(argument.clone()),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command_line(command: &str, arguments: &[&str]) -> CargoCommandLine {
        CargoCommandLine::with_arguments(
            command,
            "/project",
            arguments.iter().map(|it| (*it).to_owned()).collect(),
        )
    }

    fn names(profiles: &[CargoProfile]) -> Vec<&str> {
        profiles.iter().map(|it| it.name.as_str()).collect()
    }

    #[test]
    fn builtin_profiles_without_custom_ones() {
        assert_eq!(
            names(&manifest_profiles("[package]\nname = \"foo\"\n")),
            ["dev", "release", "test", "bench"]
        );
        assert_eq!(
            names(&manifest_profiles("not toml [")),
            ["dev", "release", "test", "bench"]
        );
    }

    #[test]
    fn custom_workspace_profiles() {
        let profiles = manifest_profiles(
            r#"
            [workspace]
            members = ["a"]

            [profile.release]
            lto = true

            [profile.release-with-debug]
            inherits = "release"
            debug = true

            [profile.ci]
            inherits = "dev"
            "#,
        );
        assert_eq!(
            names(&profiles),
            [
                "dev",
                "release",
                "test",
                "bench",
                "release-with-debug",
                "ci"
            ]
        );
        assert_eq!(profiles[4].inherits.as_deref(), Some("release"));
        assert!(!profiles[4].is_builtin());
        assert!(profiles[1].is_builtin());
    }

    #[test]
    fn dotted_profile_keys() {
        let profiles = manifest_profiles("profile.fast.inherits = \"dev\"\n");
        assert_eq!(profiles.last().map(|it| it.name.as_str()), Some("fast"));
    }

    #[test]
    fn profile_replaces_profile_options() {
        let command = with_profile(
            command_line("test", &["--release", "--lib", "--", "foo", "--exact"]),
            "ci",
        );
        assert_eq!(
            command.additional_arguments,
            ["--lib", "--profile", "ci", "--", "foo", "--exact"]
        );
        let command = with_profile(
            command_line("build", &["--profile", "dev", "--profile=x"]),
            "release",
        );
        assert_eq!(command.additional_arguments, ["--profile", "release"]);
    }

    #[test]
    fn profile_is_omitted_for_custom_subcommands() {
        for command in ["nextest", "watch", "fmt", "clean", "miri"] {
            let original = command_line(command, &["run", "--", "foo"]);
            assert_eq!(with_profile(original.clone(), "ci"), original);
        }
    }

    #[test]
    fn selected_profile_of_arguments() {
        let args = |it: &[&str]| it.iter().map(|it| (*it).to_owned()).collect::<Vec<_>>();
        assert_eq!(selected_profile(&args(&["--lib"])), None);
        assert_eq!(
            selected_profile(&args(&["--release"])).as_deref(),
            Some("release")
        );
        assert_eq!(
            selected_profile(&args(&["--profile", "ci"])).as_deref(),
            Some("ci")
        );
        assert_eq!(
            selected_profile(&args(&["--profile=ci", "--", "--profile", "x"])).as_deref(),
            Some("ci")
        );
    }
}
