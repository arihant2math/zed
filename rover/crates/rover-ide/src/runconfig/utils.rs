//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/Utils.kt

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::bundle::RsBundle;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::toolchain::tools::CargoExt;
use rover_cargo::toolchain::{BacktraceMode, CargoCommandLine, RustChannel};
use rover_db::RoverDb;

use crate::runconfig::command::CargoCommandConfiguration;
use crate::runconfig::filters::{
    Filter, RsBacktraceFilter, RsConsoleFilter, RsDbgFilter, RsExplainFilter, RsPanicFilter,
};

pub trait UtilsCargoCommandLineExt {
    fn merge_with_default(&self, default: &CargoCommandConfiguration) -> CargoCommandLine;
}

impl UtilsCargoCommandLineExt for CargoCommandLine {
    fn merge_with_default(&self, default: &CargoCommandConfiguration) -> CargoCommandLine {
        CargoCommandLine {
            backtrace_mode: default.backtrace(),
            channel: default.channel(),
            environment_variables: default.env().clone(),
            required_features: default.required_features(),
            all_features: default.all_features(),
            emulate_terminal: default.emulate_terminal(),
            with_sudo: default.with_sudo(),
            ..self.clone()
        }
    }
}

/// A run configuration for `cargo_command_line`, named `name` or after the command.
pub fn create_cargo_command_run_configuration(
    cargo_command_line: &CargoCommandLine,
    name: Option<&str>,
) -> CargoCommandConfiguration {
    let mut configuration =
        CargoCommandConfiguration::new(name.unwrap_or(&cargo_command_line.command));
    configuration.set_from_cmd(cargo_command_line);
    configuration
}

pub fn has_cargo_project(db: &RoverDb) -> bool {
    db.cargo_projects()
        .is_some_and(|projects| !projects.all_projects().is_empty())
}

/// The commands that build every Cargo project of `db`, to be run in the given project.
pub fn build_project(db: &RoverDb) -> Vec<(Arc<CargoProject>, CargoCommandLine)> {
    let mut arguments = vec!["--all".to_owned()];
    let settings = db.service::<RustProjectSettingsService>();
    if settings.compile_all_targets() {
        let all_targets = settings.toolchain().is_some_and(|toolchain| {
            toolchain
                .cargo()
                .check_support_for_build_check_all_targets()
        });
        if all_targets {
            arguments.push("--all-targets".to_owned());
        }
    }

    all_cargo_projects(db)
        .into_iter()
        .map(|cargo_project| {
            let command_line = CargoCommandLine::with_arguments(
                "build",
                cargo_project.working_directory(),
                arguments.clone(),
            );
            (cargo_project, command_line)
        })
        .collect()
}

/// The commands that clean every Cargo project of `db`, to be run in the given project.
pub fn clean_project(db: &RoverDb) -> Vec<(Arc<CargoProject>, CargoCommandLine)> {
    all_cargo_projects(db)
        .into_iter()
        .map(|cargo_project| {
            let command_line = CargoCommandLine {
                emulate_terminal: false,
                ..CargoCommandLine::new("clean", cargo_project.working_directory())
            };
            (cargo_project, command_line)
        })
        .collect()
}

fn all_cargo_projects(db: &RoverDb) -> Vec<Arc<CargoProject>> {
    db.cargo_projects()
        .map(|projects| projects.all_projects())
        .unwrap_or_default()
}

/// The Cargo project an action invoked on `file` should work with. `selected_cargo_project` is
/// the project selected in the client's Cargo view, if any.
pub fn get_appropriate_cargo_project(
    db: &RoverDb,
    file: Option<&VfsPath>,
    selected_cargo_project: Option<Arc<CargoProject>>,
) -> Option<Arc<CargoProject>> {
    let cargo_projects = db.cargo_projects()?;
    let all_projects = cargo_projects.all_projects();
    if let [only_project] = all_projects.as_slice() {
        return Some(only_project.clone());
    }

    if let Some(project) = file.and_then(|file| cargo_projects.find_project_for_file(file)) {
        return Some(project);
    }

    selected_cargo_project.or_else(|| all_projects.first().cloned())
}

pub fn create_filters(db: &RoverDb, cargo_project: Option<&CargoProject>) -> Vec<Box<dyn Filter>> {
    let mut filters: Vec<Box<dyn Filter>> = vec![Box::new(RsExplainFilter::new())];
    let dir = cargo_project.and_then(|it| it.workspace_root_dir().or_else(|| it.root_dir()));
    if let (Some(cargo_project), Some(dir)) = (cargo_project, dir) {
        filters.push(Box::new(RsConsoleFilter::new(db, dir.clone())));
        filters.push(Box::new(RsDbgFilter::new(db, dir.clone())));
        filters.push(Box::new(RsPanicFilter::new(db, dir.clone())));
        filters.push(Box::new(RsBacktraceFilter::new(
            db,
            Some(dir),
            cargo_project.workspace().cloned(),
        )));
    }
    filters
}

/// Makes `additional_arguments` request `format` for `format_option`, e.g. `--format=json`.
pub fn add_format_json_option(
    additional_arguments: &mut Vec<String>,
    format_option: &str,
    format: &str,
) {
    let format_json_option = format!("{format_option}={format}");
    let idx = additional_arguments
        .iter()
        .position(|argument| argument == format_option);
    let index_arg_with_value = additional_arguments
        .iter()
        .position(|argument| argument.starts_with(format_option));
    if let Some(idx) = idx {
        if idx < additional_arguments.len() - 1 {
            if !additional_arguments[idx + 1].starts_with('-') {
                additional_arguments[idx + 1] = format.to_owned();
            } else {
                additional_arguments.insert(idx + 1, format.to_owned());
            }
        } else {
            additional_arguments.push(format.to_owned());
        }
    } else if let Some(index) = index_arg_with_value {
        additional_arguments[index] = format_json_option;
    } else {
        additional_arguments.insert(0, format_json_option);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BuildResult {
    Binaries(Vec<String>),
    ToolchainError(ToolchainError),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToolchainError {
    pub message: String,
    pub kind: ToolchainErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolchainErrorKind {
    UnsupportedMsvc,
    UnsupportedGnu,
    UnsupportedWsl,
    MsvcWithRustGnu,
    GnuWithRustMsvc,
    WslWithNonWsl,
    NonWslWithWsl,
    Other,
}

impl ToolchainError {
    pub fn unsupported_msvc() -> ToolchainError {
        ToolchainError::bundled(
            ToolchainErrorKind::UnsupportedMsvc,
            "dialog.message.msvc.toolchain.not.supported.please.use.gnu.toolchain",
        )
    }

    pub fn unsupported_gnu() -> ToolchainError {
        ToolchainError::bundled(
            ToolchainErrorKind::UnsupportedGnu,
            "dialog.message.gnu.toolchain.not.supported.please.use.msvc.toolchain",
        )
    }

    pub fn unsupported_wsl() -> ToolchainError {
        ToolchainError::bundled(
            ToolchainErrorKind::UnsupportedWsl,
            "dialog.message.wsl.toolchain.not.supported",
        )
    }

    pub fn msvc_with_rust_gnu() -> ToolchainError {
        ToolchainError::bundled(
            ToolchainErrorKind::MsvcWithRustGnu,
            "dialog.message.msvc.debugger.cannot.be.used.with.gnu.rust.toolchain",
        )
    }

    pub fn gnu_with_rust_msvc() -> ToolchainError {
        ToolchainError::bundled(
            ToolchainErrorKind::GnuWithRustMsvc,
            "dialog.message.gnu.debugger.cannot.be.used.with.msvc.rust.toolchain",
        )
    }

    pub fn wsl_with_non_wsl() -> ToolchainError {
        ToolchainError::bundled(
            ToolchainErrorKind::WslWithNonWsl,
            "dialog.message.html.local.debugger.cannot.be.used.with.wsl.br.use.href.https.www.jetbrains.com.help.clion.how.to.use.wsl.development.environment.in.product.html.instructions.to.configure.wsl.toolchain.html",
        )
    }

    pub fn non_wsl_with_wsl() -> ToolchainError {
        ToolchainError::bundled(
            ToolchainErrorKind::NonWslWithWsl,
            "dialog.message.wsl.debugger.cannot.be.used.with.non.wsl.rust.toolchain",
        )
    }

    pub fn other(message: impl Into<String>) -> ToolchainError {
        ToolchainError {
            message: message.into(),
            kind: ToolchainErrorKind::Other,
        }
    }

    fn bundled(kind: ToolchainErrorKind, key: &str) -> ToolchainError {
        ToolchainError {
            message: RsBundle::message(key, &[]),
            kind,
        }
    }
}

/// A settings element holding `<option name="..." value="..."/>` children, the persistent form
/// of a run configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
}

impl Element {
    pub fn new(name: impl Into<String>) -> Element {
        Element {
            name: name.into(),
            attributes: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn set_attribute(&mut self, name: &str, value: &str) {
        match self.attributes.iter_mut().find(|(it, _)| it == name) {
            Some((_, old_value)) => *old_value = value.to_owned(),
            None => self.attributes.push((name.to_owned(), value.to_owned())),
        }
    }

    pub fn get_attribute_value(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(it, _)| it == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn add_content(&mut self, child: Element) {
        self.children.push(child);
    }
}

/// An enum stored in an [`Element`] by the name of its constant, `SCREAMING_SNAKE_CASE`.
pub trait ElementEnum: Copy + 'static {
    const VARIANTS: &'static [Self];

    fn constant_name(self) -> &'static str;
}

impl ElementEnum for RustChannel {
    const VARIANTS: &'static [RustChannel] = &RustChannel::ALL;

    fn constant_name(self) -> &'static str {
        match self {
            RustChannel::Default => "DEFAULT",
            RustChannel::Stable => "STABLE",
            RustChannel::Beta => "BETA",
            RustChannel::Nightly => "NIGHTLY",
            RustChannel::Dev => "DEV",
        }
    }
}

impl ElementEnum for BacktraceMode {
    const VARIANTS: &'static [BacktraceMode] = &BacktraceMode::ALL;

    fn constant_name(self) -> &'static str {
        match self {
            BacktraceMode::No => "NO",
            BacktraceMode::Short => "SHORT",
            BacktraceMode::Full => "FULL",
        }
    }
}

pub trait UtilsElementExt {
    fn write_string(&mut self, name: &str, value: &str);

    fn read_string(&self, name: &str) -> Option<String>;

    fn write_bool(&mut self, name: &str, value: bool);

    fn read_bool(&self, name: &str) -> Option<bool>;

    fn write_enum<E: ElementEnum>(&mut self, name: &str, value: E);

    fn read_enum<E: ElementEnum>(&self, name: &str) -> Option<E>;

    fn write_path(&mut self, name: &str, value: Option<&Utf8Path>);

    fn read_path(&self, name: &str) -> Option<Utf8PathBuf>;
}

impl UtilsElementExt for Element {
    fn write_string(&mut self, name: &str, value: &str) {
        let mut option = Element::new("option");
        option.set_attribute("name", name);
        option.set_attribute("value", value);
        self.add_content(option);
    }

    fn read_string(&self, name: &str) -> Option<String> {
        self.children
            .iter()
            .find(|it| it.name == "option" && it.get_attribute_value("name") == Some(name))
            .and_then(|it| it.get_attribute_value("value"))
            .map(str::to_owned)
    }

    fn write_bool(&mut self, name: &str, value: bool) {
        self.write_string(name, &value.to_string());
    }

    fn read_bool(&self, name: &str) -> Option<bool> {
        self.read_string(name)
            .map(|value| value.eq_ignore_ascii_case("true"))
    }

    fn write_enum<E: ElementEnum>(&mut self, name: &str, value: E) {
        self.write_string(name, value.constant_name());
    }

    fn read_enum<E: ElementEnum>(&self, name: &str) -> Option<E> {
        let variant_name = self.read_string(name)?;
        E::VARIANTS
            .iter()
            .copied()
            .find(|variant| variant.constant_name() == variant_name)
    }

    fn write_path(&mut self, name: &str, value: Option<&Utf8Path>) {
        if let Some(value) = value {
            self.write_string(name, &externalizable_path_url_value(value.as_str()));
        }
    }

    fn read_path(&self, name: &str) -> Option<Utf8PathBuf> {
        self.read_string(name)
            .map(|value| Utf8PathBuf::from(externalizable_path_local_path_value(&value)))
    }
}

const LOCAL_PROTOCOL: &str = "file://";

fn externalizable_path_url_value(path: &str) -> String {
    if path.is_empty() || path.contains("://") {
        return path.to_owned();
    }
    format!("{LOCAL_PROTOCOL}{}", path.replace('\\', "/"))
}

fn externalizable_path_local_path_value(url: &str) -> String {
    match url.strip_prefix(LOCAL_PROTOCOL) {
        Some(path) if cfg!(windows) => path.replace('/', "\\"),
        Some(path) => path.to_owned(),
        None => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_format(arguments: &[&str]) -> Vec<String> {
        let mut arguments: Vec<String> = arguments.iter().map(|it| (*it).to_owned()).collect();
        add_format_json_option(&mut arguments, "--format", "json");
        arguments
    }

    #[test]
    fn format_option_is_added() {
        assert_eq!(add_format(&[]), ["--format=json"]);
        assert_eq!(add_format(&["--foo"]), ["--format=json", "--foo"]);
    }

    #[test]
    fn format_option_is_replaced() {
        assert_eq!(add_format(&["--format", "pretty"]), ["--format", "json"]);
        assert_eq!(
            add_format(&["--format", "--foo"]),
            ["--format", "json", "--foo"]
        );
        assert_eq!(
            add_format(&["--foo", "--format"]),
            ["--foo", "--format", "json"]
        );
        assert_eq!(add_format(&["--format=pretty"]), ["--format=json"]);
    }

    #[test]
    fn element_round_trip() {
        let mut element = Element::new("configuration");
        element.write_string("command", "run");
        element.write_bool("withSudo", true);
        element.write_enum("channel", RustChannel::Nightly);
        element.write_path("workingDirectory", Some(Utf8Path::new("/tmp/foo")));
        element.write_path("missing", None);

        assert_eq!(element.read_string("command").as_deref(), Some("run"));
        assert_eq!(element.read_bool("withSudo"), Some(true));
        assert_eq!(element.read_enum("channel"), Some(RustChannel::Nightly));
        assert_eq!(element.read_enum::<BacktraceMode>("channel"), None);
        assert_eq!(
            element.read_string("workingDirectory").as_deref(),
            Some("file:///tmp/foo")
        );
        if !cfg!(windows) {
            assert_eq!(
                element.read_path("workingDirectory").as_deref(),
                Some(Utf8Path::new("/tmp/foo"))
            );
        }
        assert_eq!(element.read_path("missing"), None);
    }

    #[test]
    fn toolchain_error_messages() {
        let error = ToolchainError::unsupported_wsl();
        assert_eq!(error.kind, ToolchainErrorKind::UnsupportedWsl);
        assert_eq!(error.message, "WSL toolchain is not supported.");
    }
}
