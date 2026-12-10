//! Actions changing code: quick fixes and intentions, rename, and formatting.

use lsp_types as lsp;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::project::workspace::Edition;
use rover_cargo::toolchain::tools::{Rustfmt, RustfmtArgs, RustfmtProject};
use rover_core::psi::element::{AnyRsElement, PsiElement};
use rover_core::psi::rs_psi_impl_util::SearchScope;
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
use rover_ide::refactoring::{AllRenames, RenameTarget, RsRenameProcessor, UsageInfo};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::text_edit::TextEdit;
use serde::{Deserialize, Serialize};

use crate::convert;
use crate::engine::analysis::{
    reference_at, reference_range, rust_root, target_elements, token_at_position,
};
use crate::engine::diagnostics::{self, Passes};
use crate::engine::diff;
use crate::engine::flycheck;
use crate::engine::{RustfmtOptions, guarded};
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

fn rustfmt(
    db: &RoverDb,
    file_id: FileId,
    text: &str,
    additional_arguments: &str,
) -> Option<String> {
    let path = db.file_path(file_id)?;
    let projects = db.cargo_projects()?;
    let project = projects.find_project_for_file(&path)?;
    let toolchain = db
        .try_service::<RustProjectSettingsService>()?
        .toolchain()?;
    let edition = projects
        .find_package_for_file(&path)
        .map_or(Edition::default(), |package| package.edition());
    let rustfmt = Rustfmt::new(toolchain);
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
    )?;
    match output {
        Ok(output) if output.exit_code == 0 && !output.stdout.is_empty() => Some(output.stdout),
        Ok(output) => {
            tracing::debug!("rustfmt failed: {}", output.stderr);
            None
        }
        Err(error) => {
            tracing::debug!("rustfmt failed: {error}");
            None
        }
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

/// The quick fixes of the problems in `range` and the intentions available at its start.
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
    let is_name = matches!(
        SyntaxKind::from_raw(token.kind()),
        Some(SyntaxKind::IDENTIFIER | SyntaxKind::QUOTE_IDENTIFIER)
    );
    if !is_name {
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
/// engine; the engine formats whole files too when the project has no rustfmt.
pub fn format(
    db: &RoverDb,
    file_id: FileId,
    range: Option<TextRange>,
    options: &RustfmtOptions,
) -> Option<TextEdit> {
    let root = rust_root(db, file_id)?;
    let text = db.file_text(file_id)?;
    if range.is_none()
        && options.use_rustfmt
        && let Some(formatted) = rustfmt(db, file_id, &text, &options.additional_arguments)
    {
        return TextEdit::from_indels(diff::diff(&text, &formatted)).ok();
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
