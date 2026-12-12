//! The two-phase interactive refactorings: `rover/refactoring/{prepare,validate,apply}` and
//! `rover/suggestedRefactoring/apply`.
//!
//! A session replays the refactoring from the start on every request, answering its steps with
//! the inputs the user gave so far; the refactoring stops at the first step without an answer,
//! which is what the client shows next.

use anyhow::anyhow;
use lsp_types as lsp;
use rover_syntax::names_validator::RsNamesValidator;

use crate::convert;
use crate::handlers::{
    Edited, ExclusiveContext, Handled, RefactoringChange, RefactoringRun, RefactoringRunOutcome,
};
use crate::protocol::{
    ChangeSignatureInput, ChooserCandidate, ExpressionChooserData, ExpressionChooserStep,
    ExtractFunctionInput, FunctionVisibility, LspLocation, LspPosition, LspRange,
    RefactoringApplyParams, RefactoringApplyResult, RefactoringApplyStatus, RefactoringKind,
    RefactoringPrepare, RefactoringPrepareData, RefactoringPrepareParams, RefactoringPrepareResult,
    RefactoringUserInput, RefactoringValidate, RefactoringValidateParams,
    RefactoringValidateResult, SuggestedRefactoringApplyParams, SuggestedRefactoringApplyResult,
};
use crate::state::RefactoringSession;

/// The title of a refactoring.
pub fn title(kind: RefactoringKind) -> &'static str {
    match kind {
        RefactoringKind::ChangeSignature => "Change Signature",
        RefactoringKind::ExtractFunction => "Extract Function",
        RefactoringKind::Inline => "Inline",
        RefactoringKind::MoveItems => "Move",
        RefactoringKind::MoveFiles => "Move Files",
        RefactoringKind::ExtractTrait => "Extract Trait",
        RefactoringKind::ExtractStructFields => "Extract Struct Fields",
        RefactoringKind::GenerateConstructor => "Generate Constructor",
        RefactoringKind::GenerateGetter => "Generate Getter",
        RefactoringKind::GenerateSetter => "Generate Setter",
        RefactoringKind::ImplementMembers => "Implement Members",
        RefactoringKind::IntroduceVariable => "Introduce Variable",
        RefactoringKind::IntroduceConstant => "Introduce Constant",
        RefactoringKind::IntroduceParameter => "Introduce Parameter",
    }
}

fn lsp_range(range: lsp::Range) -> LspRange {
    let position = |position: lsp::Position| LspPosition {
        line: position.line,
        character: position.character,
    };
    LspRange {
        start: position(range.start),
        end: position(range.end),
    }
}

/// The step confirming a refactoring that asks the user nothing.
fn confirmation_step(kind: RefactoringKind, selection: lsp::Range) -> RefactoringPrepareData {
    RefactoringPrepareData::ExpressionChooser(ExpressionChooserData {
        step: ExpressionChooserStep::TargetExpression,
        title: title(kind).to_owned(),
        candidates: vec![ChooserCandidate {
            id: 0,
            label: title(kind).to_owned(),
            highlight_range: Some(lsp_range(selection)),
        }],
    })
}

fn input_kind(input: &RefactoringUserInput) -> &'static str {
    match input {
        RefactoringUserInput::ChangeSignature(_) => "changeSignature",
        RefactoringUserInput::ExtractFunction(_) => "extractFunction",
        RefactoringUserInput::Inline(_) => "inline",
        RefactoringUserInput::MoveItems(_) => "moveItems",
        RefactoringUserInput::MoveFiles(_) => "moveFiles",
        RefactoringUserInput::ExtractTrait(_) => "extractTrait",
        RefactoringUserInput::ExtractStructFields(_) => "extractStructFields",
        RefactoringUserInput::MemberChooser(_) => "memberChooser",
        RefactoringUserInput::ExpressionChooser(_) => "expressionChooser",
        RefactoringUserInput::CargoNewCrate(_) => "cargoNewCrate",
    }
}

fn check_identifier(name: &str, what: &str) -> Result<(), String> {
    if RsNamesValidator::is_identifier(name) {
        Ok(())
    } else {
        Err(format!("Invalid {what} name"))
    }
}

fn visibility_prefix(visibility: &str) -> String {
    let visibility = visibility.trim();
    if visibility.is_empty() {
        String::new()
    } else {
        format!("{visibility} ")
    }
}

/// The signature `rover/refactoring/validate` previews for Change Signature.
pub fn change_signature_preview(input: &ChangeSignatureInput) -> String {
    let mut preview = visibility_prefix(&input.visibility);
    if input.is_async {
        preview.push_str("async ");
    }
    if input.is_unsafe {
        preview.push_str("unsafe ");
    }
    let parameters: Vec<String> = input
        .parameters
        .iter()
        .map(|parameter| format!("{}: {}", parameter.pattern.trim(), parameter.ty.trim()))
        .collect();
    preview.push_str(&format!(
        "fn {}({})",
        input.name.trim(),
        parameters.join(", ")
    ));
    let return_type = input.return_type.trim();
    if !return_type.is_empty() && return_type != "()" {
        preview.push_str(&format!(" -> {return_type}"));
    }
    preview
}

/// The signature `rover/refactoring/validate` previews for Extract Function.
pub fn extract_function_preview(input: &ExtractFunctionInput) -> String {
    let visibility = match input.visibility {
        FunctionVisibility::Public => "pub ",
        FunctionVisibility::Private => "",
    };
    let parameters: Vec<String> = input
        .parameters
        .iter()
        .filter(|parameter| parameter.selected)
        .map(|parameter| {
            let mutability = if parameter.is_mutable { "mut " } else { "" };
            match &parameter.ty {
                Some(ty) => format!("{mutability}{}: {ty}", parameter.name),
                None => format!("{mutability}{}", parameter.name),
            }
        })
        .collect();
    format!(
        "{visibility}fn {}({})",
        input.name.trim(),
        parameters.join(", ")
    )
}

/// Checks the input of the current step on its own, returning the signature to preview.
pub fn check_input(
    step: &RefactoringPrepareData,
    input: &RefactoringUserInput,
) -> Result<Option<String>, String> {
    if step.kind_name() != input_kind(input) {
        return Err(format!(
            "Expected the input of a `{}` step, got `{}`",
            step.kind_name(),
            input_kind(input)
        ));
    }
    match (step, input) {
        (_, RefactoringUserInput::ChangeSignature(input)) => {
            check_identifier(input.name.trim(), "function")?;
            for parameter in &input.parameters {
                if parameter.pattern.trim().is_empty() {
                    return Err("Parameter pattern can't be empty".to_owned());
                }
                if parameter.ty.trim().is_empty() {
                    return Err(format!(
                        "Type of parameter `{}` can't be empty",
                        parameter.pattern.trim()
                    ));
                }
                if parameter.old_index.is_none() && parameter.default_value.trim().is_empty() {
                    return Err(format!(
                        "Default value of new parameter `{}` can't be empty",
                        parameter.pattern.trim()
                    ));
                }
            }
            Ok(Some(change_signature_preview(input)))
        }
        (_, RefactoringUserInput::ExtractFunction(input)) => {
            check_identifier(input.name.trim(), "function")?;
            for parameter in input.parameters.iter().filter(|it| it.selected) {
                check_identifier(&parameter.name, "parameter")?;
            }
            Ok(Some(extract_function_preview(input)))
        }
        (_, RefactoringUserInput::ExtractTrait(input)) => {
            check_identifier(input.name.trim(), "trait")?;
            if input.selected.is_empty() {
                return Err("Select at least one member".to_owned());
            }
            Ok(None)
        }
        (_, RefactoringUserInput::ExtractStructFields(input)) => {
            check_identifier(input.name.trim(), "struct")?;
            Ok(None)
        }
        (
            RefactoringPrepareData::MemberChooser(data),
            RefactoringUserInput::MemberChooser(input),
        ) => {
            if input.selected.is_empty() && !data.allow_empty_selection && !data.members.is_empty()
            {
                return Err("Select at least one member".to_owned());
            }
            Ok(None)
        }
        (
            RefactoringPrepareData::ExpressionChooser(data),
            RefactoringUserInput::ExpressionChooser(input),
        ) => {
            if !data.candidates.iter().any(|it| it.id == input.selected) {
                return Err("Choose one of the candidates".to_owned());
            }
            Ok(None)
        }
        (_, RefactoringUserInput::MoveItems(input)) => {
            if input.target_path.trim().is_empty() {
                return Err("Target file can't be empty".to_owned());
            }
            if input.selected.is_empty() {
                return Err("Select at least one item to move".to_owned());
            }
            Ok(None)
        }
        (_, RefactoringUserInput::MoveFiles(input)) => {
            if input.target_dir.trim().is_empty() {
                return Err("Target directory can't be empty".to_owned());
            }
            Ok(None)
        }
        (_, RefactoringUserInput::CargoNewCrate(input)) => {
            if input.crate_name.trim().is_empty() {
                return Err("Crate name can't be empty".to_owned());
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn run(
    cx: &ExclusiveContext<'_>,
    session: &RefactoringSession,
    answers: &[crate::protocol::RefactoringUserInput],
    ignore_conflicts: bool,
) -> RefactoringRunOutcome {
    cx.hooks.run_refactoring(
        cx.sandbox,
        &RefactoringRun {
            kind: session.kind,
            selection: session.selection,
            files: &session.files,
            answers,
            ignore_conflicts,
        },
    )
}

/// Whether the file of the session changed since it started.
fn is_stale(cx: &ExclusiveContext<'_>, session: &RefactoringSession) -> bool {
    cx.db()
        .file_text(session.selection.file_id)
        .is_none_or(|text| text != session.text)
}

const STALE: &str = "The file changed since the refactoring started";

fn unknown_session(session_id: &str) -> String {
    format!("Unknown refactoring session `{session_id}`")
}

pub(crate) fn prepare(
    cx: &ExclusiveContext<'_>,
    params: RefactoringPrepareParams,
) -> Handled<RefactoringPrepare> {
    let selection = cx.file_range(&params.text_document, params.selection)?;
    let files = params
        .file_uris
        .iter()
        .map(|uri| cx.file_id(uri))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let text = cx
        .db()
        .file_text(selection.file_id)
        .ok_or_else(|| anyhow!("file {:?} has no text", selection.file_id))?;
    let outcome = cx.hooks.run_refactoring(
        cx.sandbox,
        &RefactoringRun {
            kind: params.kind,
            selection,
            files: &files,
            answers: &[],
            ignore_conflicts: false,
        },
    );
    let (step, confirm_only) = match outcome {
        RefactoringRunOutcome::NeedsInput(step) => (step, false),
        RefactoringRunOutcome::Done(change) if change.edit.is_empty() => {
            return Ok(RefactoringPrepareResult::Error {
                error: "Nothing to refactor here".to_owned(),
            });
        }
        RefactoringRunOutcome::Done(_) | RefactoringRunOutcome::Conflicts(_) => {
            (confirmation_step(params.kind, params.selection), true)
        }
        RefactoringRunOutcome::NotApplicable(error) | RefactoringRunOutcome::Failed(error) => {
            return Ok(RefactoringPrepareResult::Error { error });
        }
    };
    let session_id = cx.state.next_id();
    cx.state.refactorings.lock().insert(
        session_id.clone(),
        RefactoringSession::new(
            params.kind,
            selection,
            files,
            text,
            step.clone(),
            confirm_only,
        ),
    );
    Ok(RefactoringPrepareResult::Ready {
        session_id,
        data: step,
    })
}

fn invalid(error: impl Into<String>) -> RefactoringValidateResult {
    RefactoringValidateResult {
        valid: false,
        error: Some(error.into()),
        signature_preview: None,
        warning: None,
    }
}

pub(crate) fn validate(
    cx: &ExclusiveContext<'_>,
    params: RefactoringValidateParams,
) -> Handled<RefactoringValidate> {
    let Some(session) = cx.state.refactorings.lock().get(&params.session_id) else {
        return Ok(invalid(unknown_session(&params.session_id)));
    };
    if is_stale(cx, &session) {
        return Ok(invalid(STALE));
    }
    let signature_preview = match check_input(&session.step, &params.input) {
        Ok(preview) => preview,
        Err(error) => return Ok(invalid(error)),
    };
    let answers = session.answers_with(&params.input);
    let result = match run(cx, &session, &answers, false) {
        RefactoringRunOutcome::NeedsInput(_) | RefactoringRunOutcome::Done(_) => {
            RefactoringValidateResult {
                valid: true,
                error: None,
                signature_preview,
                warning: None,
            }
        }
        RefactoringRunOutcome::Conflicts(conflicts) => RefactoringValidateResult {
            valid: true,
            error: None,
            signature_preview,
            warning: Some(conflicts.join("\n")),
        },
        RefactoringRunOutcome::NotApplicable(error) | RefactoringRunOutcome::Failed(error) => {
            RefactoringValidateResult {
                signature_preview,
                ..invalid(error)
            }
        }
    };
    Ok(result)
}

fn applied(
    cx: &ExclusiveContext<'_>,
    change: &RefactoringChange,
) -> anyhow::Result<RefactoringApplyResult> {
    let next_selection = change
        .selection
        .map(|selection| {
            anyhow::Ok(LspLocation {
                uri: convert::file_url(cx.db(), selection.file_id)?.to_string(),
                range: lsp_range(cx.range_after_edit(&change.edit, selection)?),
            })
        })
        .transpose()?;
    let linked_edit_ranges = change
        .linked_ranges
        .iter()
        .map(|range| Ok(lsp_range(cx.range_after_edit(&change.edit, *range)?)))
        .collect::<anyhow::Result<_>>()?;
    Ok(RefactoringApplyResult {
        next_selection,
        linked_edit_ranges,
        ..RefactoringApplyResult::applied()
    })
}

pub(crate) fn apply(
    cx: &ExclusiveContext<'_>,
    params: RefactoringApplyParams,
) -> anyhow::Result<Edited<RefactoringApplyResult>> {
    let session_id = params.session_id;
    let Some(session) = cx.state.refactorings.lock().get(&session_id) else {
        return Ok(Edited::Immediate(RefactoringApplyResult::error(
            unknown_session(&session_id),
        )));
    };
    if is_stale(cx, &session) {
        cx.state.refactorings.lock().remove(&session_id);
        return Ok(Edited::Immediate(RefactoringApplyResult::error(STALE)));
    }
    if let Err(error) = check_input(&session.step, &params.input) {
        return Ok(Edited::Immediate(RefactoringApplyResult::error(error)));
    }
    let answers = session.answers_with(&params.input);
    let outcome = run(cx, &session, &answers, params.force_ignore_conflicts);
    let change = match outcome {
        RefactoringRunOutcome::NeedsInput(step) => {
            cx.state
                .refactorings
                .lock()
                .advance(&session_id, answers, step.clone());
            return Ok(Edited::Immediate(RefactoringApplyResult::needs_step(step)));
        }
        RefactoringRunOutcome::Conflicts(conflicts) => {
            return Ok(Edited::Immediate(RefactoringApplyResult {
                status: RefactoringApplyStatus::Conflicts,
                conflicts,
                ..RefactoringApplyResult::applied()
            }));
        }
        RefactoringRunOutcome::Failed(error) => {
            return Ok(Edited::Immediate(RefactoringApplyResult::error(error)));
        }
        RefactoringRunOutcome::NotApplicable(error) => {
            cx.state.refactorings.lock().remove(&session_id);
            return Ok(Edited::Immediate(RefactoringApplyResult::error(error)));
        }
        RefactoringRunOutcome::Done(change) => change,
    };
    cx.state.refactorings.lock().remove(&session_id);
    let result = applied(cx, &change)?;
    if change.edit.is_empty() {
        return Ok(Edited::Immediate(result));
    }
    Ok(Edited::ApplyEdit {
        edit: convert::workspace_edit(cx.db(), &change.edit)?,
        label: Some(title(session.kind).to_owned()),
        applied: result,
        rejected: RefactoringApplyResult::error("The editor did not apply the refactoring"),
    })
}

pub(crate) fn apply_suggested(
    cx: &ExclusiveContext<'_>,
    params: SuggestedRefactoringApplyParams,
) -> anyhow::Result<Edited<SuggestedRefactoringApplyResult>> {
    let failed = |error: String| {
        Ok(Edited::Immediate(SuggestedRefactoringApplyResult {
            applied: false,
            error: Some(error),
        }))
    };
    let Some(refactoring) = cx.state.suggested.lock().get(&params.id) else {
        return failed(format!("Unknown suggested refactoring `{}`", params.id));
    };
    let edit = match cx.hooks.apply_suggested_refactoring(
        cx.sandbox,
        &refactoring,
        &params.new_parameter_values,
    ) {
        Ok(edit) => edit,
        Err(error) => return failed(error),
    };
    cx.state.suggested.lock().remove(&params.id);
    if edit.is_empty() {
        return Ok(Edited::Immediate(SuggestedRefactoringApplyResult {
            applied: true,
            error: None,
        }));
    }
    Ok(Edited::ApplyEdit {
        edit: convert::workspace_edit(cx.db(), &edit)?,
        label: Some(refactoring.label.clone()),
        applied: SuggestedRefactoringApplyResult {
            applied: true,
            error: None,
        },
        rejected: SuggestedRefactoringApplyResult {
            applied: false,
            error: Some("The editor did not apply the refactoring".to_owned()),
        },
    })
}
