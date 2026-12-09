//! The external linter run by `rust-analyzer/runFlycheck`: `cargo check` or `cargo clippy` on
//! the Cargo projects, outside of any database snapshot, its messages reported as the
//! diagnostics of the `rustc` source.

use std::sync::Arc;
use std::time::Instant;

use camino::{Utf8Path, Utf8PathBuf};
use lsp_types as lsp;
use rover_base::cancel::CancellationToken;
use rover_base::ids::FileId;
use rover_base::notifications::LoggingNotificationSink;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::{
    RsExternalLinterProjectSettingsService, RustProjectSettingsService,
};
use rover_cargo::toolchain::tools::{
    CargoCheckArgs, CargoExt, CargoProjectContext, CargoProjectInfo,
};
use rover_cargo::toolchain::{ExternalLinter, RustChannel};
use rover_cargo::toolchain::impl_::rustc_message::RustcMessage;
use rover_db::RoverDb;
use rover_ide::annotator::RsExternalLinterResult;
use rustc_hash::FxHashMap;

use crate::config::{ExternalLinterOptions, LinterChannel, LinterTool};
use crate::convert;

/// The source of the diagnostics of the external linter, which Zed treats as disk-based.
pub const FLYCHECK_SOURCE: &str = "rustc";

/// Stores the linter options in the settings of the engine.
pub fn configure(db: &RoverDb, options: &ExternalLinterOptions) {
    let Some(settings) = db.try_service::<RsExternalLinterProjectSettingsService>() else {
        return;
    };
    settings.modify(|state| {
        state.tool = match options.tool {
            LinterTool::CargoCheck => ExternalLinter::CargoCheck,
            LinterTool::Clippy => ExternalLinter::Clippy,
        };
        state.additional_arguments = options.additional_arguments.clone();
        state.channel = match options.channel {
            LinterChannel::Default => RustChannel::Default,
            LinterChannel::Stable => RustChannel::Stable,
            LinterChannel::Beta => RustChannel::Beta,
            LinterChannel::Nightly => RustChannel::Nightly,
            LinterChannel::Dev => RustChannel::Dev,
        };
        state.envs = options.envs.clone();
        state.run_on_the_fly = options.run_on_the_fly;
    });
}

/// The Cargo projects of the commands, detached from the database.
struct ProjectContext {
    projects: Vec<Arc<CargoProject>>,
    use_offline: bool,
}

impl CargoProjectContext for ProjectContext {
    fn find_cargo_project(
        &self,
        _additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<CargoProjectInfo> {
        let project = match self.projects.as_slice() {
            [single] => single,
            projects => projects
                .iter()
                .find(|project| Some(project.working_directory()) == working_directory)?,
        };
        Some(CargoProjectInfo {
            workspace: project.workspace().cloned(),
            rustc_version: project.rustc_info().and_then(|it| it.version.clone()),
        })
    }

    fn use_offline(&self) -> bool {
        self.use_offline
    }
}

fn severity(level: &str) -> lsp::DiagnosticSeverity {
    match level {
        "error" | "error: internal compiler error" => lsp::DiagnosticSeverity::ERROR,
        "warning" => lsp::DiagnosticSeverity::WARNING,
        "help" => lsp::DiagnosticSeverity::HINT,
        _ => lsp::DiagnosticSeverity::INFORMATION,
    }
}

/// The text of a file the linter reports about: the one of the database, which matches the
/// disk for saved documents, or the one on disk.
fn file_text(db: &RoverDb, path: &Utf8Path) -> Option<(VfsPath, Arc<str>)> {
    let vfs_path = VfsPath::new_local(path);
    let text = db
        .vfs()
        .file_id(&vfs_path)
        .and_then(|file_id: FileId| db.file_text(file_id))
        .or_else(|| std::fs::read_to_string(path).ok().map(Arc::from))?;
    Some((vfs_path, text))
}

fn message_text(message: &RustcMessage) -> String {
    let mut text = message.message.clone();
    for child in &message.children {
        if child.message.is_empty() {
            continue;
        }
        text.push('\n');
        text.push_str(&child.level);
        text.push_str(": ");
        text.push_str(&child.message);
    }
    text
}

/// The diagnostics of the messages of a linter run in `working_directory`.
pub fn diagnostics(
    db: &RoverDb,
    working_directory: &Utf8Path,
    result: &RsExternalLinterResult,
    out: &mut FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>,
) {
    let mut texts: FxHashMap<Utf8PathBuf, Option<(lsp::Url, LineIndex, Arc<str>)>> =
        FxHashMap::default();
    for top in &result.messages {
        let message = &top.message;
        if message.message.starts_with("aborting due to")
            || message.message.starts_with("cannot continue")
        {
            continue;
        }
        let Some(span) = message.main_span() else {
            continue;
        };
        let path = working_directory.join(&span.file_name);
        let entry = texts.entry(path.clone()).or_insert_with(|| {
            let (vfs_path, text) = file_text(db, &path)?;
            let url = convert::url(&vfs_path).ok()?;
            Some((url, LineIndex::new(&text), text))
        });
        let Some((url, line_index, text)) = entry else {
            continue;
        };
        let end = TextSize::new(span.byte_end.min(text.len() as u32));
        let start = TextSize::new(span.byte_start).min(end);
        let range = convert::range(line_index, TextRange::new(start, end));
        let (code, code_description) = match &message.code {
            Some(code) => {
                let (code, description) = convert::diagnostic_code(&code.code);
                (Some(code), description)
            }
            None => (None, None),
        };
        out.entry(url.clone()).or_default().push(lsp::Diagnostic {
            range,
            severity: Some(severity(&message.level)),
            code,
            code_description,
            source: Some(FLYCHECK_SOURCE.to_owned()),
            message: message_text(message),
            ..lsp::Diagnostic::default()
        });
    }
}

/// Runs the external linter on the Cargo project of `file_id`, or on all of them.
pub fn run(
    db: &RoverDb,
    file_id: Option<FileId>,
    options: &ExternalLinterOptions,
    cancel: &CancellationToken,
) -> Option<FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>> {
    configure(db, options);
    let service = db.cargo_projects()?;
    let settings = db.try_service::<RustProjectSettingsService>()?;
    let toolchain = settings.toolchain()?;
    let all_projects = service.all_projects();
    let projects: Vec<Arc<CargoProject>> = match file_id.and_then(|it| db.file_path(it)) {
        Some(path) => service.find_project_for_file(&path).into_iter().collect(),
        None => all_projects.clone(),
    };
    let context = ProjectContext {
        projects: all_projects,
        use_offline: settings.use_offline(),
    };
    let tool = match options.tool {
        LinterTool::CargoCheck => ExternalLinter::CargoCheck,
        LinterTool::Clippy => ExternalLinter::Clippy,
    };
    let channel = db
        .try_service::<RsExternalLinterProjectSettingsService>()
        .map_or(RustChannel::Default, |it| it.channel());
    let mut diagnostics_by_file = FxHashMap::default();
    for project in projects {
        let working_directory = project.working_directory();
        let args = CargoCheckArgs::for_cargo_project(
            working_directory,
            settings.compile_all_targets(),
            tool,
            &options.additional_arguments,
            channel,
            options.envs.clone(),
        );
        let started = Instant::now();
        let output = toolchain
            .cargo_or_wrapper(Some(working_directory))
            .check_project(&context, cancel, &args, &LoggingNotificationSink)
            .inspect_err(|error| tracing::error!("the external linter failed: {error}"))
            .ok()?;
        if output.is_cancelled || cancel.is_cancelled() {
            return None;
        }
        let lines: Vec<String> = output
            .stdout_lines()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let execution_time = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let result = RsExternalLinterResult::new(&lines, execution_time);
        diagnostics(db, working_directory, &result, &mut diagnostics_by_file);
    }
    Some(diagnostics_by_file)
}
