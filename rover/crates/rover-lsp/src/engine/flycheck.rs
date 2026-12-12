//! The external linter run by `rust-analyzer/runFlycheck`: `cargo check` or `cargo clippy` on
//! the Cargo projects, outside of any database snapshot, its messages reported as the
//! diagnostics of the `rustc` source. Their fixes travel in the `data` of the diagnostics and
//! are offered as code actions applying all the replacements of a suggestion at once. The
//! imports of `unused_imports` warnings travel there too, for "Optimize imports".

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
use rover_cargo::toolchain::impl_::rustc_message::RustcMessage;
use rover_cargo::toolchain::tools::{
    CargoCheckArgs, CargoExt, CargoProjectContext, CargoProjectInfo,
};
use rover_cargo::toolchain::{ExternalLinter, RustChannel};
use rover_db::RoverDb;
use rover_ide::annotator::{ExternalLinterFix, RsExternalLinterResult, external_linter_fixes};
use rover_ide::framework::FileRange;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

use crate::config::{ExternalLinterOptions, LinterChannel, LinterTool};
use crate::convert;
use crate::protocol::{UnusedImportSpan, UnusedImportsData};

/// The source of the diagnostics of the external linter, which Zed treats as disk-based.
pub const FLYCHECK_SOURCE: &str = "rustc";

/// The lint of unused imports, whose diagnostics carry [`UnusedImportsData`].
pub const UNUSED_IMPORTS_LINT: &str = "unused_imports";

/// The unused imports of `message` in the file `file_name` with the contents `text`, or `None`
/// if `message` is not an `unused_imports` warning. Imports produced by macros are skipped, as
/// their spans are not the text of the import.
pub fn unused_imports_data(
    message: &RustcMessage,
    file_name: &str,
    text: &str,
) -> Option<UnusedImportsData> {
    if message.code.as_ref()?.code != UNUSED_IMPORTS_LINT {
        return None;
    }
    let unused_imports: Vec<UnusedImportSpan> = message
        .spans
        .iter()
        .filter(|span| {
            span.is_primary
                && span.is_valid()
                && span.expansion.is_none()
                && span.file_name == file_name
        })
        .filter_map(|span| {
            let text = text.get(span.byte_start as usize..span.byte_end as usize)?;
            Some(UnusedImportSpan {
                start: span.byte_start,
                end: span.byte_end,
                text: text.to_owned(),
            })
        })
        .collect();
    (!unused_imports.is_empty()).then_some(UnusedImportsData { unused_imports })
}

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

/// The text of a file the linter reports about: the one on disk, which the linter checked
/// (Zed maps the diagnostics of disk-based sources through the unsaved changes), or the one
/// of the database for files that are not on disk.
fn file_text(db: &RoverDb, path: &Utf8Path) -> Option<(VfsPath, Arc<str>)> {
    let vfs_path = VfsPath::new_local(path);
    let text = std::fs::read_to_string(path)
        .ok()
        .map(Arc::from)
        .or_else(|| {
            db.vfs()
                .file_id(&vfs_path)
                .and_then(|file_id: FileId| db.file_text(file_id))
        })?;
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

/// The fixes of a diagnostic of the linter, kept in its `data`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlycheckData {
    /// The offset of the start of the diagnostic when the linter ran.
    offset: u32,
    #[serde(default)]
    fixes: Vec<FlycheckFix>,
    /// The imports of an `unused_imports` warning, read back as [`UnusedImportsData`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unused_imports: Vec<UnusedImportSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlycheckFix {
    title: String,
    is_preferred: bool,
    edits: Vec<FlycheckEdit>,
}

/// The replacement of `start..end`, which was `original` when the linter ran, with
/// `new_text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlycheckEdit {
    uri: lsp::Url,
    start: u32,
    end: u32,
    original: String,
    new_text: String,
}

impl FlycheckFix {
    fn new(fix: ExternalLinterFix) -> Option<FlycheckFix> {
        let is_preferred = fix.is_preferred();
        let edits = fix
            .edits
            .into_iter()
            .map(|edit| {
                Some(FlycheckEdit {
                    uri: convert::url(&VfsPath::new_local(&edit.path)).ok()?,
                    start: edit.range.start().into(),
                    end: edit.range.end().into(),
                    original: edit.original,
                    new_text: edit.text,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(FlycheckFix {
            title: fix.title,
            is_preferred,
            edits,
        })
    }
}

/// The URL, line index and text of a file the linter reported messages for.
type FileText = (lsp::Url, Arc<LineIndex>, Arc<str>);

/// The diagnostics of the messages of a linter run in `working_directory`.
pub fn diagnostics(
    db: &RoverDb,
    working_directory: &Utf8Path,
    result: &RsExternalLinterResult,
    out: &mut FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>,
) {
    let mut texts: FxHashMap<Utf8PathBuf, Option<FileText>> = FxHashMap::default();
    let mut text_of = |path: &Utf8Path| {
        texts
            .entry(path.to_owned())
            .or_insert_with(|| {
                let (vfs_path, text) = file_text(db, path)?;
                let url = convert::url(&vfs_path).ok()?;
                Some((url, Arc::new(LineIndex::new(&text)), text))
            })
            .clone()
    };
    // Cargo repeats the messages of targets sharing files, as with `--all-targets`
    let mut reported: FxHashSet<(lsp::Url, lsp::Range, String)> = FxHashSet::default();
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
        let Some((url, line_index, text)) = text_of(&path) else {
            continue;
        };
        let end = TextSize::new(span.byte_end.min(text.len() as u32));
        let start = TextSize::new(span.byte_start).min(end);
        let range = convert::range(&line_index, TextRange::new(start, end));
        let message_text = message_text(message);
        if !reported.insert((url.clone(), range, message_text.clone())) {
            continue;
        }
        let unused_imports = unused_imports_data(message, &span.file_name, &text)
            .map_or_else(Vec::new, |data| data.unused_imports);
        let (code, code_description) = match &message.code {
            Some(code) => {
                let (code, description) = convert::diagnostic_code(&code.code);
                (Some(code), description)
            }
            None => (None, None),
        };
        let fixes: Vec<FlycheckFix> =
            external_linter_fixes(message, working_directory, &mut |path| {
                text_of(path).map(|(_, _, text)| text)
            })
            .into_iter()
            .filter_map(FlycheckFix::new)
            .collect();
        let data = (!fixes.is_empty() || !unused_imports.is_empty())
            .then(|| {
                serde_json::to_value(FlycheckData {
                    offset: start.into(),
                    fixes,
                    unused_imports,
                })
                .ok()
            })
            .flatten();
        out.entry(url).or_default().push(lsp::Diagnostic {
            range,
            severity: Some(severity(&message.level)),
            code,
            code_description,
            source: Some(FLYCHECK_SOURCE.to_owned()),
            message: message_text,
            data,
            ..lsp::Diagnostic::default()
        });
    }
}

/// The fixes of the linter diagnostics of `context` as code actions, each applying all its
/// edits at once. An edit applies if the text it replaces did not change since the linter
/// ran, possibly moved like the diagnostic itself in its own file.
pub fn code_actions(
    db: &RoverDb,
    range: FileRange,
    context: &lsp::CodeActionContext,
) -> Vec<lsp::CodeActionOrCommand> {
    let Ok(uri) = convert::file_url(db, range.file_id) else {
        return Vec::new();
    };
    let Some(line_index) = db.line_index(range.file_id) else {
        return Vec::new();
    };
    let mut actions = Vec::new();
    for diagnostic in &context.diagnostics {
        if diagnostic.source.as_deref() != Some(FLYCHECK_SOURCE) {
            continue;
        }
        let Some(data) = diagnostic
            .data
            .clone()
            .and_then(|data| serde_json::from_value::<FlycheckData>(data).ok())
        else {
            continue;
        };
        let current = u32::from(convert::offset(&line_index, diagnostic.range.start));
        let shift = i64::from(current) - i64::from(data.offset);
        for fix in &data.fixes {
            let Some(edit) = workspace_edit(db, &uri, shift, fix) else {
                continue;
            };
            actions.push(lsp::CodeActionOrCommand::CodeAction(lsp::CodeAction {
                title: fix.title.clone(),
                kind: Some(lsp::CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diagnostic.clone()]),
                edit: Some(edit),
                is_preferred: fix.is_preferred.then_some(true),
                ..lsp::CodeAction::default()
            }));
        }
    }
    actions
}

/// The edit applying all the edits of `fix`, `None` if one of them is outdated. The edits of
/// the document `uri` are moved by `shift` if they still apply that way.
fn workspace_edit(
    db: &RoverDb,
    uri: &lsp::Url,
    shift: i64,
    fix: &FlycheckFix,
) -> Option<lsp::WorkspaceEdit> {
    let mut by_document: FxHashMap<&lsp::Url, Vec<&FlycheckEdit>> = FxHashMap::default();
    for edit in &fix.edits {
        by_document.entry(&edit.uri).or_default().push(edit);
    }
    let mut changes = std::collections::HashMap::new();
    for (document, edits) in by_document {
        let file_id = convert::file_id(db, document).ok()?;
        let text = db.file_text(file_id)?;
        let line_index = db.line_index(file_id)?;
        let shifts: &[i64] = if document == uri && shift != 0 {
            &[shift, 0]
        } else {
            &[0]
        };
        let ranges = shifts
            .iter()
            .find_map(|&shift| current_ranges(&text, &edits, shift))?;
        let text_edits = edits
            .iter()
            .zip(ranges)
            .map(|(edit, range)| lsp::TextEdit {
                range: convert::range(&line_index, range),
                new_text: edit.new_text.clone(),
            })
            .collect();
        changes.insert(document.clone(), text_edits);
    }
    Some(lsp::WorkspaceEdit {
        changes: Some(changes),
        ..lsp::WorkspaceEdit::default()
    })
}

/// The ranges of `edits` moved by `shift`, if they all still contain the text they replace.
fn current_ranges(text: &str, edits: &[&FlycheckEdit], shift: i64) -> Option<Vec<TextRange>> {
    edits
        .iter()
        .map(|edit| {
            let start = u32::try_from(i64::from(edit.start) + shift).ok()?;
            let end = u32::try_from(i64::from(edit.end) + shift).ok()?;
            let current = text.get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)?;
            (current == edit.original)
                .then(|| TextRange::new(TextSize::new(start), TextSize::new(end)))
        })
        .collect()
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
