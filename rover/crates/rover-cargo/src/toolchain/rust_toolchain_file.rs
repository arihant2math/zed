use std::fs;
use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};

use crate::cargo::CargoConstants;
use crate::util::{ToolchainUtilPathExt, expand_user_home};

use super::rs_local_toolchain::explicit_rustup_toolchain;
use super::tools::{Cargo, Rustc, Rustup};
use super::{RsLocalToolchain, RsToolchainBase, get_toolchain};

/// The toolchain a `rust-toolchain` or `rust-toolchain.toml` file pins for its directory.
///
/// See <https://rust-lang.github.io/rustup/overrides.html#the-toolchain-file>.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustToolchainFile {
    pub file: Utf8PathBuf,
    pub toolchain: PinnedToolchain,
    pub components: Vec<String>,
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinnedToolchain {
    /// A release channel (`stable`, `1.75`, `nightly-2024-01-01`) or the name of a custom
    /// toolchain registered with `rustup toolchain link`, e.g. `ferrocene`.
    Channel(String),
    /// The installation directory of a custom toolchain.
    Path(Utf8PathBuf),
}

impl RustToolchainFile {
    /// The toolchain file closest to `directory`, looking through its ancestors like rustup.
    /// In a directory with both files, `rust-toolchain` wins.
    pub fn find(directory: &Utf8Path) -> Option<RustToolchainFile> {
        directory.ancestors().find_map(|dir| {
            [
                CargoConstants::TOOLCHAIN_FILE,
                CargoConstants::TOOLCHAIN_TOML_FILE,
            ]
            .iter()
            .map(|name| dir.join(name))
            .find(|file| file.is_file())
            .and_then(|file| RustToolchainFile::read(&file))
        })
    }

    pub fn read(file: &Utf8Path) -> Option<RustToolchainFile> {
        let text = fs::read_to_string(file).ok()?;
        RustToolchainFile::parse(file, &text)
    }

    /// Parses the TOML format or the legacy format consisting of a single channel name.
    pub fn parse(file: &Utf8Path, text: &str) -> Option<RustToolchainFile> {
        let trimmed = text.trim();
        if !trimmed.is_empty() && !trimmed.contains(['\n', '=', '[']) {
            return Some(RustToolchainFile {
                file: file.to_owned(),
                toolchain: PinnedToolchain::Channel(trimmed.to_owned()),
                components: Vec::new(),
                targets: Vec::new(),
            });
        }
        let table: toml::Table = text.parse().ok()?;
        let toolchain = table.get("toolchain")?.as_table()?;
        let strings = |key: &str| -> Vec<String> {
            toolchain
                .get(key)
                .and_then(|it| it.as_array())
                .into_iter()
                .flatten()
                .filter_map(|it| it.as_str().map(str::to_owned))
                .collect()
        };
        let pinned = if let Some(path) = toolchain.get("path").and_then(|it| it.as_str()) {
            let path = Utf8PathBuf::from(expand_user_home(path));
            let path = if path.is_absolute() {
                path
            } else {
                file.parent().unwrap_or(Utf8Path::new("")).join(path)
            };
            PinnedToolchain::Path(path)
        } else {
            let channel = toolchain.get("channel")?.as_str()?.trim();
            if channel.is_empty() {
                return None;
            }
            PinnedToolchain::Channel(channel.to_owned())
        };
        Some(RustToolchainFile {
            file: file.to_owned(),
            toolchain: pinned,
            components: strings("components"),
            targets: strings("targets"),
        })
    }

    pub fn presentable_toolchain(&self) -> String {
        match &self.toolchain {
            PinnedToolchain::Channel(channel) => channel.clone(),
            PinnedToolchain::Path(path) => path.to_string(),
        }
    }
}

/// How a project with a toolchain file is synced with the configured toolchain.
#[derive(Debug, Clone)]
pub enum ProjectToolchain {
    /// The configured toolchain already honours the file: it has no file, or the configured
    /// toolchain consists of rustup proxies and the pinned toolchain is installed.
    Configured,
    /// The toolchain the file pins, found next to the configured one.
    Pinned(Arc<dyn RsToolchainBase>),
    /// The file pins a toolchain that rustup doesn't have, so the configured rustup proxies
    /// run its default toolchain `name` instead.
    Default {
        file: RustToolchainFile,
        name: String,
        toolchain: Arc<dyn RsToolchainBase>,
    },
    /// The file pins a toolchain that isn't installed.
    Missing(RustToolchainFile),
}

/// The toolchain to sync the project in `project_directory` with. Rustup proxies pick the
/// toolchain of a `rust-toolchain.toml` themselves, but a toolchain configured by its
/// installation directory (e.g. `~/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin`)
/// would silently ignore the file, and proxies fail (or download it) when it isn't installed.
pub fn project_toolchain(
    configured: &Arc<dyn RsToolchainBase>,
    project_directory: &Utf8Path,
) -> ProjectToolchain {
    project_toolchain_with(
        configured,
        project_directory,
        proxy_rustup_home().as_deref(),
        explicit_rustup_toolchain().is_some(),
    )
}

/// [`project_toolchain`] with `proxy_home`, the rustup home of rustup proxies, and whether the
/// user set `RUSTUP_TOOLCHAIN`, which wins over toolchain files.
fn project_toolchain_with(
    configured: &Arc<dyn RsToolchainBase>,
    project_directory: &Utf8Path,
    proxy_home: Option<&Utf8Path>,
    explicit_rustup_toolchain: bool,
) -> ProjectToolchain {
    let Some(file) = RustToolchainFile::find(project_directory) else {
        return ProjectToolchain::Configured;
    };
    if configured.has_executable(Rustup::NAME) {
        return proxy_toolchain(configured, file, proxy_home, explicit_rustup_toolchain);
    }
    let candidates = match &file.toolchain {
        PinnedToolchain::Path(path) => vec![path.join("bin"), path.clone()],
        PinnedToolchain::Channel(channel) => {
            let rustup_homes = rustup_homes(configured.location());
            rustup_homes
                .iter()
                .flat_map(|home| toolchain_dirs(&home.join("toolchains"), channel))
                .map(|dir| dir.join("bin"))
                .collect()
        }
    };
    let Some(bin) = candidates.into_iter().find(|it| is_toolchain_bin(it)) else {
        return ProjectToolchain::Missing(file);
    };
    if same_dir(&bin, configured.location()) {
        return ProjectToolchain::Configured;
    }
    match get_toolchain(&bin) {
        Some(toolchain) => ProjectToolchain::Pinned(toolchain),
        None => ProjectToolchain::Missing(file),
    }
}

/// Rustup proxies run the toolchain of the file if it is installed in `home`, and the default
/// toolchain of rustup otherwise, which the toolchain file doesn't name.
fn proxy_toolchain(
    configured: &Arc<dyn RsToolchainBase>,
    file: RustToolchainFile,
    home: Option<&Utf8Path>,
    explicit_rustup_toolchain: bool,
) -> ProjectToolchain {
    if explicit_rustup_toolchain {
        return ProjectToolchain::Configured;
    }
    let Some(home) = home.filter(|it| it.join("toolchains").is_dir()) else {
        return ProjectToolchain::Configured;
    };
    let toolchains = home.join("toolchains");
    let installed = match &file.toolchain {
        PinnedToolchain::Path(path) => path.is_dir(),
        PinnedToolchain::Channel(channel) => !toolchain_dirs(&toolchains, channel).is_empty(),
    };
    if installed {
        return ProjectToolchain::Configured;
    }
    match default_rustup_toolchain(home) {
        Some(name) if !toolchain_dirs(&toolchains, &name).is_empty() => ProjectToolchain::Default {
            toolchain: Arc::new(RsLocalToolchain::with_rustup_toolchain(
                configured.location(),
                name.clone(),
            )),
            file,
            name,
        },
        _ => ProjectToolchain::Missing(file),
    }
}

/// The rustup home the proxies use: `RUSTUP_HOME`, by default `~/.rustup`.
fn proxy_rustup_home() -> Option<Utf8PathBuf> {
    match std::env::var("RUSTUP_HOME") {
        Ok(home) if !home.is_empty() => Some(Utf8PathBuf::from(home)),
        _ => Some(Utf8PathBuf::from(expand_user_home("~/.rustup"))),
    }
}

/// `default_toolchain` of the `settings.toml` of the rustup home `home`.
fn default_rustup_toolchain(home: &Utf8Path) -> Option<String> {
    let settings: toml::Table = fs::read_to_string(home.join("settings.toml"))
        .ok()?
        .parse()
        .ok()?;
    let name = settings.get("default_toolchain")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn is_toolchain_bin(dir: &Utf8Path) -> bool {
    dir.has_executable(Cargo::NAME) && dir.has_executable(Rustc::NAME)
}

fn same_dir(a: &Utf8Path, b: &Utf8Path) -> bool {
    match (a.canonicalize_utf8(), b.canonicalize_utf8()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The rustup homes that may contain the pinned toolchain: the one `location` belongs to (as in
/// `<rustup home>/toolchains/<name>/bin`), `RUSTUP_HOME` and `~/.rustup`.
fn rustup_homes(location: &Utf8Path) -> Vec<Utf8PathBuf> {
    let mut homes = Vec::new();
    let mut add = |home: Utf8PathBuf| {
        if home.join("toolchains").is_dir() && !homes.contains(&home) {
            homes.push(home);
        }
    };
    let owning_home = location
        .ancestors()
        .find(|it| it.file_name() == Some("toolchains"))
        .and_then(Utf8Path::parent);
    if let Some(home) = owning_home {
        add(home.to_owned());
    }
    if let Ok(home) = std::env::var("RUSTUP_HOME")
        && !home.is_empty()
    {
        add(Utf8PathBuf::from(home));
    }
    add(Utf8PathBuf::from(expand_user_home("~/.rustup")));
    homes
}

/// The installed toolchains named `channel`, with the host triple rustup appends to release
/// channels (`stable` is installed as `stable-x86_64-unknown-linux-gnu`). Toolchains built for
/// the architecture and OS of the running process come first.
fn toolchain_dirs(toolchains: &Utf8Path, channel: &str) -> Vec<Utf8PathBuf> {
    let exact = toolchains.join(channel);
    let mut result = Vec::new();
    if exact.is_dir() {
        result.push(exact);
    }
    let Ok(entries) = toolchains.read_dir_utf8() else {
        return result;
    };
    let prefix = format!("{channel}-");
    let mut with_host: Vec<Utf8PathBuf> = entries
        .flatten()
        .filter(|it| {
            it.file_name()
                .strip_prefix(&prefix)
                .is_some_and(looks_like_target_triple)
        })
        .map(|it| it.into_path())
        .collect();
    with_host.sort_by_key(|it| {
        let name = it.file_name().unwrap_or_default();
        let native = name.contains(std::env::consts::ARCH) && name.contains(host_os());
        (!native, name.to_owned())
    });
    result.extend(with_host);
    result
}

/// Distinguishes `stable-x86_64-unknown-linux-gnu` from `nightly-2024-01-01-...` when looking
/// for `nightly`: the rest must be a target triple, not a date.
fn looks_like_target_triple(text: &str) -> bool {
    text.split('-').count() >= 2 && !text.starts_with(|it: char| it.is_ascii_digit())
}

fn host_os() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Option<RustToolchainFile> {
        RustToolchainFile::parse(Utf8Path::new("/p/rust-toolchain.toml"), text)
    }

    #[test]
    fn legacy_format() {
        let file = parse("nightly-2024-01-01\n").unwrap();
        assert_eq!(
            file.toolchain,
            PinnedToolchain::Channel("nightly-2024-01-01".to_owned())
        );
        assert!(parse("   \n").is_none());
    }

    #[test]
    fn toml_format() {
        let file = parse(
            r#"
            [toolchain]
            channel = "1.75"
            components = ["rust-src", "clippy"]
            targets = ["thumbv7em-none-eabihf"]
            "#,
        )
        .unwrap();
        assert_eq!(file.toolchain, PinnedToolchain::Channel("1.75".to_owned()));
        assert_eq!(file.components, ["rust-src", "clippy"]);
        assert_eq!(file.targets, ["thumbv7em-none-eabihf"]);
        assert_eq!(file.presentable_toolchain(), "1.75");

        let file = parse("[toolchain]\npath = \"toolchains/ferrocene\"\n").unwrap();
        assert_eq!(
            file.toolchain,
            PinnedToolchain::Path(Utf8PathBuf::from("/p/toolchains/ferrocene"))
        );
        let file = parse("[toolchain]\npath = \"/opt/ferrocene\"\n").unwrap();
        assert_eq!(
            file.toolchain,
            PinnedToolchain::Path(Utf8PathBuf::from("/opt/ferrocene"))
        );

        assert!(parse("[toolchain]\ncomponents = [\"rust-src\"]\n").is_none());
        assert!(parse("[toolchain\n").is_none());
    }

    #[test]
    fn triples() {
        assert!(looks_like_target_triple("x86_64-unknown-linux-gnu"));
        assert!(looks_like_target_triple("aarch64-apple-darwin"));
        assert!(!looks_like_target_triple(
            "2024-01-01-x86_64-unknown-linux-gnu"
        ));
        assert!(!looks_like_target_triple("gnu"));
    }
}

#[cfg(all(test, unix))]
mod fs_tests {
    use super::*;
    use crate::toolchain::flavors::tests::create_tools;

    #[test]
    fn find_closest_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let nested = root.join("a/b");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"beta\"\n",
        )
        .unwrap();
        assert_eq!(
            RustToolchainFile::find(&nested).unwrap().toolchain,
            PinnedToolchain::Channel("beta".to_owned())
        );
        fs::write(root.join("a/rust-toolchain"), "nightly\n").unwrap();
        fs::write(
            root.join("a/rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.70\"\n",
        )
        .unwrap();
        let file = RustToolchainFile::find(&nested).unwrap();
        assert_eq!(file.file, root.join("a/rust-toolchain"));
        assert_eq!(
            file.toolchain,
            PinnedToolchain::Channel("nightly".to_owned())
        );
    }

    #[test]
    fn pinned_toolchain_next_to_configured_one() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let toolchains = root.join("rustup/toolchains");
        let triple = format!("{}-unknown-{}-gnu", std::env::consts::ARCH, host_os());
        let stable = toolchains.join(format!("stable-{triple}/bin"));
        let pinned = toolchains.join(format!("1.75.0-{triple}/bin"));
        let ferrocene = toolchains.join("ferrocene/bin");
        for bin in [&stable, &pinned, &ferrocene] {
            create_tools(bin, &["cargo", "rustc"]);
        }
        let configured = get_toolchain(&stable).unwrap();
        let project = root.join("project");
        fs::create_dir_all(&project).unwrap();

        assert!(matches!(
            project_toolchain(&configured, &project),
            ProjectToolchain::Configured
        ));

        let toolchain_file = project.join("rust-toolchain.toml");
        fs::write(&toolchain_file, "[toolchain]\nchannel = \"1.75.0\"\n").unwrap();
        let ProjectToolchain::Pinned(toolchain) = project_toolchain(&configured, &project) else {
            panic!("the pinned toolchain should be used");
        };
        assert_eq!(toolchain.location(), pinned);

        fs::write(&toolchain_file, "[toolchain]\nchannel = \"ferrocene\"\n").unwrap();
        let ProjectToolchain::Pinned(toolchain) = project_toolchain(&configured, &project) else {
            panic!("the linked toolchain should be used");
        };
        assert_eq!(toolchain.location(), ferrocene);

        fs::write(&toolchain_file, "[toolchain]\nchannel = \"stable\"\n").unwrap();
        assert!(matches!(
            project_toolchain(&configured, &project),
            ProjectToolchain::Configured
        ));

        let custom = root.join("custom");
        create_tools(&custom.join("bin"), &["cargo", "rustc"]);
        fs::write(&toolchain_file, "[toolchain]\npath = \"../custom\"\n").unwrap();
        let ProjectToolchain::Pinned(toolchain) = project_toolchain(&configured, &project) else {
            panic!("the toolchain at the pinned path should be used");
        };
        assert_eq!(
            toolchain.location().canonicalize_utf8().unwrap(),
            custom.join("bin").canonicalize_utf8().unwrap()
        );

        fs::write(&toolchain_file, "[toolchain]\nchannel = \"1.60.0\"\n").unwrap();
        let ProjectToolchain::Missing(file) = project_toolchain(&configured, &project) else {
            panic!("a missing pinned toolchain must be reported");
        };
        assert_eq!(file.presentable_toolchain(), "1.60.0");

        let proxies = root.join("cargo/bin");
        create_tools(&proxies, &["cargo", "rustc", "rustup"]);
        let proxies = get_toolchain(&proxies).unwrap();
        let home = root.join("rustup");
        let resolve =
            |explicit: bool| project_toolchain_with(&proxies, &project, Some(&home), explicit);
        assert!(matches!(resolve(false), ProjectToolchain::Missing(_)));
        assert!(matches!(resolve(true), ProjectToolchain::Configured));

        fs::write(
            home.join("settings.toml"),
            format!("default_toolchain = \"stable-{triple}\"\n"),
        )
        .unwrap();
        let ProjectToolchain::Default {
            file,
            name,
            toolchain,
        } = resolve(false)
        else {
            panic!("the proxies should run the default toolchain");
        };
        assert_eq!(file.presentable_toolchain(), "1.60.0");
        assert_eq!(name, format!("stable-{triple}"));
        assert_eq!(toolchain.location(), proxies.location());
        let command = toolchain.patch_command_line(std::process::Command::new("cargo"), false);
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "RUSTUP_TOOLCHAIN"
                    && value == Some(std::ffi::OsStr::new(&name)))
        );

        for pinned in ["1.75.0", "stable", "ferrocene"] {
            fs::write(
                &toolchain_file,
                format!("[toolchain]\nchannel = \"{pinned}\"\n"),
            )
            .unwrap();
            assert!(
                matches!(resolve(false), ProjectToolchain::Configured),
                "{pinned}"
            );
        }
        fs::write(&toolchain_file, "[toolchain]\npath = \"../missing\"\n").unwrap();
        assert!(matches!(resolve(false), ProjectToolchain::Default { .. }));
        fs::write(&toolchain_file, "[toolchain]\npath = \"../custom\"\n").unwrap();
        assert!(matches!(resolve(false), ProjectToolchain::Configured));

        fs::write(
            home.join("settings.toml"),
            "default_toolchain = \"nightly\"\n",
        )
        .unwrap();
        fs::write(&toolchain_file, "[toolchain]\nchannel = \"1.60.0\"\n").unwrap();
        assert!(matches!(resolve(false), ProjectToolchain::Missing(_)));
        assert!(matches!(
            project_toolchain_with(&proxies, &project, Some(&root.join("no-rustup")), false),
            ProjectToolchain::Configured
        ));
    }
}
