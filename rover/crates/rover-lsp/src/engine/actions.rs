//! Actions changing code: quick fixes and intentions, rename, and formatting.

use lsp_types as lsp;
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::notifications::LoggingNotificationSink;
use rover_base::text::{TextRange, TextSize};
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::project::workspace::Edition;
use rover_cargo::toolchain::tools::{Rustfmt, RustfmtArgs, RustfmtProject};
use rover_core::psi::element::{AnyRsElement, PsiElement};
use rover_core::psi::rs_psi_impl_util::SearchScope;
use rover_core::resolve::ref_::RsFormatCaptureReference;
use rover_db::edit::{PsiTransaction, WorkspaceEdit};
use rover_db::index::SourceRootKind;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_ide::formatter::settings::RsCodeStyleSettings;
use rover_ide::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use rover_ide::framework::{
    ActionContext, Annotation, CommonCodeStyleSettings, Editor, FilePosition, FileRange,
    IntentionAction, find_applicable_intention, format_file, format_ranges,
};
use rover_ide::intentions::ALL_INTENTIONS;
use rover_ide::refactoring::{
    AllRenames, ExternalUnusedImport, ImportOptimizerOptions, RenameTarget, RsImportOptimizer,
    RsRenameProcessor, RustfmtImportStyle, UsageInfo,
};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::text_edit::TextEdit;
use serde::{Deserialize, Serialize};

use crate::config::InitializationOptions;
use crate::convert;
use crate::engine::analysis::{
    reference_at, reference_range, rust_root, target_elements, token_at_position,
};
use crate::engine::diagnostics::{self, Passes};
use crate::engine::diff;
use crate::engine::flycheck;
use crate::engine::{RustfmtOptions, guarded};
use crate::protocol::UnusedImportsData;
use crate::sandbox::Sandbox;

/// What a code action applies, kept in its `data` until it is resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ActionData {
    #[serde(rename_all = "camelCase")]
    Fix {
        uri: lsp::Url,
        annotation_start: u32,
        annotation_end: u32,
        message: String,
        index: usize,
        name: String,
    },
    #[serde(rename_all = "camelCase")]
    Intention {
        uri: lsp::Url,
        start: u32,
        end: u32,
        index: usize,
        text: String,
    },
}

/// What came of formatting a file with rustfmt.
enum RustfmtOutcome {
    /// There is no rustfmt for the file: it isn't in a Cargo project, there is no toolchain or
    /// rustfmt isn't installed.
    Unavailable,
    Formatted(String),
    Failed,
}

fn rustfmt(
    db: &RoverDb,
    file_id: FileId,
    text: &str,
    additional_arguments: &str,
) -> RustfmtOutcome {
    let Some((path, projects)) = db.file_path(file_id).zip(db.cargo_projects()) else {
        return RustfmtOutcome::Unavailable;
    };
    let Some(project) = projects.find_project_for_file(&path) else {
        return RustfmtOutcome::Unavailable;
    };
    let Some(toolchain) = db
        .try_service::<RustProjectSettingsService>()
        .and_then(|settings| settings.toolchain())
    else {
        return RustfmtOutcome::Unavailable;
    };
    let rustfmt = Rustfmt::new(toolchain);
    if !rustfmt.is_available() {
        return RustfmtOutcome::Unavailable;
    }
    let edition = projects
        .find_package_for_file(&path)
        .map_or(Edition::default(), |package| package.edition());
    let output = rustfmt.reformat_text_document(
        RustfmtProject {
            working_directory: project.working_directory(),
            rustc_version: project.rustc_info().and_then(|info| info.version.as_ref()),
        },
        &RustfmtArgs {
            additional_arguments: additional_arguments.to_owned(),
            ..RustfmtArgs::default()
        },
        edition,
        &path,
        text,
    );
    let failure = match output {
        None => return RustfmtOutcome::Unavailable,
        Some(Ok(output)) if output.exit_code == 0 && !output.stdout.is_empty() => {
            return RustfmtOutcome::Formatted(output.stdout);
        }
        Some(Ok(output)) => output.stderr,
        Some(Err(error)) => error.to_string(),
    };
    tracing::debug!("rustfmt failed: {failure}");
    if rustfmt.check_need_install(project.working_directory(), &LoggingNotificationSink) {
        RustfmtOutcome::Unavailable
    } else {
        RustfmtOutcome::Failed
    }
}

pub(crate) fn editor_at(db: &RoverDb, range: FileRange) -> Option<Editor> {
    let mut editor = Editor::for_file(db, range.file_id)?;
    editor.move_caret_to_offset(range.range.start());
    if !range.range.is_empty() {
        editor.set_selection(range.range.start(), range.range.end());
    }
    Some(editor)
}

fn range_of(start: u32, end: u32) -> Option<TextRange> {
    TextRange::try_new(TextSize::new(start), TextSize::new(end))
}

/// The quick fixes of the problems in `range`, the intentions available at its start and,
/// when asked for explicitly, the organization of the imports of the file.
pub fn code_actions(
    db: &RoverDb,
    range: FileRange,
    context: &lsp::CodeActionContext,
    options: &InitializationOptions,
) -> Vec<lsp::CodeActionOrCommand> {
    let Ok(uri) = convert::file_url(db, range.file_id) else {
        return Vec::new();
    };
    let Some(line_index) = db.line_index(range.file_id) else {
        return Vec::new();
    };
    let wants = |kind: &lsp::CodeActionKind| {
        context
            .only
            .as_ref()
            .is_none_or(|only| only.iter().any(|it| kind.as_str().starts_with(it.as_str())))
    };
    let mut actions = Vec::new();
    if wants(&lsp::CodeActionKind::QUICKFIX) {
        let annotations =
            diagnostics::annotations(db, range.file_id, Passes::ALL, Some(range.range));
        for annotation in &annotations {
            let Some(message) = &annotation.message else {
                continue;
            };
            let diagnostic = convert::diagnostic(&line_index, annotation);
            for (index, fix) in annotation.fixes.iter().enumerate() {
                let name = fix.name();
                let data = ActionData::Fix {
                    uri: uri.clone(),
                    annotation_start: annotation.range.start().into(),
                    annotation_end: annotation.range.end().into(),
                    message: message.clone(),
                    index,
                    name: name.clone(),
                };
                actions.push(lsp::CodeActionOrCommand::CodeAction(lsp::CodeAction {
                    title: name,
                    kind: Some(lsp::CodeActionKind::QUICKFIX),
                    diagnostics: diagnostic.clone().map(|it| vec![it]),
                    is_preferred: (index == 0).then_some(true),
                    data: serde_json::to_value(data).ok(),
                    ..lsp::CodeAction::default()
                }));
            }
        }
        actions.extend(flycheck::code_actions(db, range, context));
    }
    let reported: Vec<lsp::Diagnostic> = context
        .diagnostics
        .iter()
        .filter(|diagnostic| UnusedImportsData::from_diagnostic(diagnostic).is_some())
        .cloned()
        .collect();
    let title = RsBundle::message("intention.name.optimize.imports", &[]);
    let has_fix = actions.iter().any(|action| {
        matches!(action, lsp::CodeActionOrCommand::CodeAction(action) if action.title == title)
    });
    if wants(&lsp::CodeActionKind::QUICKFIX)
        && !reported.is_empty()
        && !has_fix
        && let Some(edit) = organize_imports(db, range.file_id, &context.diagnostics, options)
    {
        actions.push(lsp::CodeActionOrCommand::CodeAction(lsp::CodeAction {
            title: title.clone(),
            kind: Some(lsp::CodeActionKind::QUICKFIX),
            diagnostics: Some(reported),
            edit: Some(edit),
            ..lsp::CodeAction::default()
        }));
    }
    let organizes_imports = context.only.as_ref().is_some_and(|only| {
        only.iter().any(|kind| {
            lsp::CodeActionKind::SOURCE_ORGANIZE_IMPORTS
                .as_str()
                .starts_with(kind.as_str())
        })
    });
    if organizes_imports
        && let Some(edit) = organize_imports(db, range.file_id, &context.diagnostics, options)
    {
        actions.push(lsp::CodeActionOrCommand::CodeAction(lsp::CodeAction {
            title,
            kind: Some(lsp::CodeActionKind::SOURCE_ORGANIZE_IMPORTS),
            edit: Some(edit),
            ..lsp::CodeAction::default()
        }));
    }
    if wants(&lsp::CodeActionKind::REFACTOR_REWRITE)
        && let (Some(root), Some(editor)) = (rust_root(db, range.file_id), editor_at(db, range))
    {
        for (index, intention) in ALL_INTENTIONS.iter().enumerate() {
            let applicable = guarded(&intention.family_name(), || {
                find_applicable_intention(db, &editor, &root, *intention)
            })
            .flatten();
            let Some(applicable) = applicable else {
                continue;
            };
            let data = ActionData::Intention {
                uri: uri.clone(),
                start: range.range.start().into(),
                end: range.range.end().into(),
                index,
                text: applicable.text().to_owned(),
            };
            actions.push(lsp::CodeActionOrCommand::CodeAction(lsp::CodeAction {
                title: applicable.text().to_owned(),
                kind: Some(lsp::CodeActionKind::REFACTOR_REWRITE),
                data: serde_json::to_value(data).ok(),
                ..lsp::CodeAction::default()
            }));
        }
    }
    actions
}

/// The imports of `diagnostics` the external linter reported unused.
fn external_unused_imports(diagnostics: &[lsp::Diagnostic]) -> Vec<ExternalUnusedImport> {
    let mut imports: Vec<ExternalUnusedImport> = diagnostics
        .iter()
        .filter_map(UnusedImportsData::from_diagnostic)
        .flat_map(|data| data.unused_imports)
        .filter_map(|span| {
            Some(ExternalUnusedImport {
                range: range_of(span.start, span.end)?,
                text: span.text,
            })
        })
        .collect();
    imports.sort_by_key(|import| (import.range.start(), import.range.end()));
    imports.dedup();
    imports
}

/// The import layout of rustfmt for `file_id`: the one of the closest `rustfmt.toml`, the
/// defaults of rustfmt if the project formats with it, `None` for the layout of the engine.
pub(crate) fn rustfmt_import_style(
    db: &RoverDb,
    file_id: FileId,
    options: &RustfmtOptions,
) -> Option<RustfmtImportStyle> {
    let path = db.file_path(file_id)?;
    let configured = path.as_local().and_then(|path| {
        path.ancestors().skip(1).find_map(|directory| {
            RustfmtImportStyle::CONFIG_FILES
                .iter()
                .find_map(|name| std::fs::read_to_string(directory.join(name)).ok())
        })
    });
    match configured {
        Some(config) => Some(RustfmtImportStyle::parse(&config)),
        None => options.use_rustfmt.then(RustfmtImportStyle::default),
    }
}

/// The edit of `source.organizeImports`: "Optimize imports" with the unused imports the
/// external linter reported in `diagnostics`. Computed on a snapshot, off the main loop of the
/// server, and cancelled by changes of the documents.
pub(crate) fn organize_imports(
    db: &RoverDb,
    file_id: FileId,
    diagnostics: &[lsp::Diagnostic],
    options: &InitializationOptions,
) -> Option<lsp::WorkspaceEdit> {
    if db.source_root(file_id) != SourceRootKind::Workspace {
        return None;
    }
    let import_options = ImportOptimizerOptions {
        external_unused: external_unused_imports(diagnostics),
        large_file_threshold: Some(options.organize_imports.large_file_threshold),
        rustfmt: rustfmt_import_style(db, file_id, &options.rustfmt),
    };
    let edit = guarded("Optimize imports", || {
        RsImportOptimizer::optimize_imports(db, file_id, &import_options)
    })
    .flatten()?;
    let mut transaction = PsiTransaction::new();
    transaction.add_file_edit(file_id, edit).ok()?;
    convert::workspace_edit(db, &transaction.into_workspace_edit())
        .inspect_err(|error| tracing::error!("failed to convert the optimized imports: {error:#}"))
        .ok()
}

/// Computes the edit of a code action by applying it in the sandbox.
pub fn resolve_code_action(sandbox: &Sandbox, mut action: lsp::CodeAction) -> lsp::CodeAction {
    let Some(data) = action
        .data
        .clone()
        .and_then(|data| serde_json::from_value::<ActionData>(data).ok())
    else {
        return action;
    };
    let edit = sandbox.run(|db| match &data {
        ActionData::Fix {
            uri,
            annotation_start,
            annotation_end,
            message,
            index,
            name,
        } => {
            let file_id = convert::file_id(db, uri).ok()?;
            let range = range_of(*annotation_start, *annotation_end)?;
            apply_fix(db, file_id, range, message, *index, name)
        }
        ActionData::Intention {
            uri,
            start,
            end,
            index,
            text,
        } => {
            let file_id = convert::file_id(db, uri).ok()?;
            let range = FileRange {
                file_id,
                range: range_of(*start, *end)?,
            };
            apply_intention(db, range, *index, text)
        }
    });
    if let Some(edit) = edit {
        match convert::workspace_edit(sandbox.db(), &edit) {
            Ok(edit) => action.edit = Some(edit),
            Err(error) => tracing::error!(
                "failed to convert the edit of `{}`: {error:#}",
                action.title
            ),
        }
    }
    action
}

fn apply_fix(
    db: &RoverDb,
    file_id: FileId,
    range: TextRange,
    message: &str,
    index: usize,
    name: &str,
) -> Option<WorkspaceEdit> {
    let annotations: Vec<Annotation> =
        diagnostics::annotations(db, file_id, Passes::ALL, Some(range));
    let fix = annotations
        .iter()
        .filter(|annotation| {
            annotation.range == range && annotation.message.as_deref() == Some(message)
        })
        .find_map(|annotation| annotation.fixes.get(index).filter(|fix| fix.name() == name))?;
    let mut editor = editor_at(
        db,
        FileRange {
            file_id,
            range: TextRange::empty(range.start()),
        },
    )?;
    let mut ctx = ActionContext::new(db).with_editor(&mut editor);
    guarded(name, || fix.apply(&mut ctx))?;
    ctx.finish().ok()
}

fn apply_intention(
    db: &RoverDb,
    range: FileRange,
    index: usize,
    text: &str,
) -> Option<WorkspaceEdit> {
    let intention: &dyn IntentionAction = *ALL_INTENTIONS.get(index)?;
    let root = rust_root(db, range.file_id)?;
    let mut editor = editor_at(db, range)?;
    let applicable = find_applicable_intention(db, &editor, &root, intention)
        .filter(|applicable| applicable.text() == text)?;
    let mut ctx = ActionContext::new(db).with_editor(&mut editor);
    guarded(text, || intention.invoke(&mut ctx, applicable))?;
    ctx.finish().ok()
}

/// The element to rename at `position` and the range of its name there.
fn rename_target(
    db: &RoverDb,
    position: FilePosition,
) -> Result<(AnyRsElement, TextRange), String> {
    let token = token_at_position(db, position).ok_or("Nothing to rename here")?;
    let capture = RsFormatCaptureReference::at_offset(db, &token, position.offset);
    let is_name = matches!(
        SyntaxKind::from_raw(token.kind()),
        Some(SyntaxKind::IDENTIFIER | SyntaxKind::QUOTE_IDENTIFIER)
    );
    if !is_name && capture.is_none() {
        return Err("Nothing to rename here".to_owned());
    }
    let element = target_elements(db, position)
        .into_iter()
        .next()
        .ok_or("Cannot find the declaration to rename")?;
    if !RsRenameProcessor.can_process_element(&RenameTarget::Element(element.clone())) {
        return Err("This element cannot be renamed".to_owned());
    }
    let file_id = element
        .psi()
        .file_id()
        .ok_or("Elements of macro expansions cannot be renamed")?;
    if db.source_root(file_id) != SourceRootKind::Workspace {
        return Err("Elements of libraries cannot be renamed".to_owned());
    }
    if let Some(capture) = capture {
        return Ok((element, capture.absolute_range()));
    }
    let range = reference_at(db, &token)
        .and_then(|reference| reference_range(db, reference.as_ref()))
        .filter(|range| range.contains_range(token.text_range()))
        .unwrap_or_else(|| token.text_range());
    Ok((element, range))
}

pub fn prepare_rename(db: &RoverDb, position: FilePosition) -> Result<Option<TextRange>, String> {
    rename_target(db, position).map(|(_, range)| Some(range))
}

pub fn rename(
    db: &RoverDb,
    position: FilePosition,
    new_name: &str,
) -> Result<WorkspaceEdit, String> {
    let (element, _) = rename_target(db, position)?;
    let trimmed = new_name.trim_start_matches('\'');
    if !RsNamesValidator::is_identifier(new_name) && !RsNamesValidator::is_identifier(trimmed) {
        return Err(format!("`{new_name}` is not a valid identifier"));
    }
    let processor = RsRenameProcessor;
    let target = processor.substitute_element_to_rename(db, &RenameTarget::Element(element), None);
    let scope = SearchScope::Global(GlobalSearchScope::Project);
    let mut all_renames = AllRenames::default();
    processor.prepare_renaming_with_scope(db, &target, new_name, &mut all_renames, &scope);
    processor.prepare_renaming(db, &target, new_name, &mut all_renames);
    let mut transaction = PsiTransaction::new();
    for (target, name) in &all_renames {
        let usages: Vec<UsageInfo> = processor
            .find_references(db, target, &scope, false)
            .into_iter()
            .map(|reference| UsageInfo::from_reference(db, reference))
            .collect();
        processor
            .rename_element(db, &mut transaction, target, name, &usages)
            .map_err(|error| error.to_string())?;
    }
    Ok(transaction.into_workspace_edit())
}

/// Reformats a Rust file with rustfmt, or only `range` of it with the formatter of the
/// engine; the engine formats whole files too when there is no rustfmt for the file. The
/// formatters never both format a file: when rustfmt fails, the file stays as it is.
/// Semantic errors in the file don't prevent formatting, only syntax errors do.
pub fn format(
    db: &RoverDb,
    file_id: FileId,
    range: Option<TextRange>,
    options: &RustfmtOptions,
) -> Option<TextEdit> {
    let root = rust_root(db, file_id)?;
    let text = db.file_text(file_id)?;
    if range.is_none() && options.use_rustfmt {
        match rustfmt(db, file_id, &text, &options.additional_arguments) {
            RustfmtOutcome::Formatted(formatted) => {
                return TextEdit::from_indels(diff::diff(&text, &formatted)).ok();
            }
            RustfmtOutcome::Failed => return None,
            RustfmtOutcome::Unavailable => {}
        }
    }
    if db.parse_rust_file(file_id)?.has_errors() && range.is_none() {
        return None;
    }
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    Some(match range {
        Some(range) => format_ranges(&*model, &text, &[range], settings.common_settings()),
        None => format_file(&*model, &text, settings.common_settings()),
    })
}
