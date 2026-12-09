//! Interactive refactoring modals and choosers.

pub mod change_signature_modal;
pub mod choosers;
pub mod extract_function_modal;
pub mod extract_member_modals;
pub mod inline_modal;
pub mod member_chooser_modal;
pub mod move_files_modal;
pub mod move_items_modal;
pub mod suggested_refactoring;

use std::path::PathBuf;

use editor::Editor;
use gpui::{App, Context, Entity, TaskExt as _, WeakEntity, Window};
use language::point_to_lsp;
use lsp::{TextDocumentIdentifier, Uri};
use project::CodeAction;
use serde::Deserialize;
use serde_json::Value;
use text::ToPointUtf16 as _;
use util::ResultExt as _;
use workspace::Workspace;

use crate::{
    RoverClient,
    editor_actions::{BufferSelection, document_uri, show_error_toast},
    new_crate_modal::{show_new_crate_modal, show_server_missing_toast},
    protocol::{
        RefactoringKind, RefactoringPrepare, RefactoringPrepareData, RefactoringPrepareParams,
        RefactoringPrepareResult,
    },
};
use change_signature_modal::ChangeSignatureModal;
use choosers::ExpressionChooserPopover;
use extract_function_modal::ExtractFunctionModal;
use extract_member_modals::{ExtractStructFieldsModal, ExtractTraitModal};
use inline_modal::InlineRefactoringModal;
use member_chooser_modal::MemberChooserModal;
use move_files_modal::MoveFilesModal;
use move_items_modal::MoveTopLevelItemsModal;

/// The argument of [`crate::protocol::TRIGGER_REFACTORING_COMMAND`]. The document and selection
/// default to the range of the code action or code lens that carried the command.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerRefactoringArgs {
    pub kind: RefactoringKind,
    #[serde(default)]
    pub text_document: Option<TextDocumentIdentifier>,
    #[serde(default)]
    pub selection: Option<lsp::Range>,
    #[serde(default)]
    pub file_uris: Vec<Uri>,
}

enum RefactoringNotification {}

/// The files a refactoring of `kind` started in `document` operates on.
pub fn default_file_uris(kind: RefactoringKind, document: &TextDocumentIdentifier) -> Vec<Uri> {
    match kind {
        RefactoringKind::MoveFiles => vec![document.uri.clone()],
        _ => Vec::new(),
    }
}

/// Starts the refactoring `kind` at the selection of the workspace's active editor.
pub fn invoke_refactoring(
    kind: RefactoringKind,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(editor) = workspace.active_item_as::<Editor>(cx) else {
        return;
    };
    let Some(selection) = BufferSelection::of(editor.read(cx), cx) else {
        show_server_missing_toast::<RefactoringNotification>(workspace, cx);
        return;
    };
    let text_document = selection.text_document();
    let params = RefactoringPrepareParams {
        kind,
        file_uris: default_file_uris(kind, &text_document),
        text_document,
        selection: selection.newest_range(),
    };
    prepare_refactoring(
        selection.client,
        params,
        cx.entity().downgrade(),
        Some(editor.downgrade()),
        window,
        cx,
    );
}

/// Handles a code action or code lens resolving to [`crate::protocol::TRIGGER_REFACTORING_COMMAND`].
pub fn trigger_refactoring_command(
    action: &CodeAction,
    arguments: &[Value],
    editor: &mut Editor,
    window: &mut Window,
    cx: &mut Context<Editor>,
) {
    let Some(args) = arguments.first().and_then(|argument| {
        serde_json::from_value::<TriggerRefactoringArgs>(argument.clone()).log_err()
    }) else {
        return;
    };
    let Some(workspace) = editor.workspace() else {
        return;
    };
    let Some((client, text_document, range)) = code_action_target(action, editor, cx) else {
        workspace.update(cx, |workspace, cx| {
            show_server_missing_toast::<RefactoringNotification>(workspace, cx)
        });
        return;
    };
    let text_document = args.text_document.unwrap_or(text_document);
    let file_uris = if args.file_uris.is_empty() {
        default_file_uris(args.kind, &text_document)
    } else {
        args.file_uris
    };
    let params = RefactoringPrepareParams {
        kind: args.kind,
        text_document,
        selection: args.selection.unwrap_or(range),
        file_uris,
    };
    prepare_refactoring(
        client,
        params,
        workspace.downgrade(),
        Some(cx.entity().downgrade()),
        window,
        cx,
    );
}

/// The server, document and range a code action applies to, falling back to the newest
/// selection when the action's buffer is no longer part of the editor.
fn code_action_target(
    action: &CodeAction,
    editor: &Editor,
    cx: &App,
) -> Option<(RoverClient, TextDocumentIdentifier, lsp::Range)> {
    let buffer = editor
        .buffer()
        .read(cx)
        .buffer(action.range.start.buffer_id);
    let Some(buffer) = buffer else {
        let selection = BufferSelection::of(editor, cx)?;
        return Some((
            selection.client.clone(),
            selection.text_document(),
            selection.newest_range(),
        ));
    };
    let client = RoverClient::for_buffer(editor.project()?, &buffer, cx)?;
    let buffer = buffer.read(cx);
    let uri = document_uri(buffer, cx)?;
    let snapshot = buffer.snapshot();
    let range = lsp::Range::new(
        point_to_lsp(action.range.start.to_point_utf16(&snapshot)),
        point_to_lsp(action.range.end.to_point_utf16(&snapshot)),
    );
    Some((client, TextDocumentIdentifier::new(uri), range))
}

/// Sends `rover/refactoring/prepare` and opens the dialog for the step the server answers with.
pub fn prepare_refactoring(
    client: RoverClient,
    params: RefactoringPrepareParams,
    workspace: WeakEntity<Workspace>,
    editor: Option<WeakEntity<Editor>>,
    window: &mut Window,
    cx: &mut App,
) {
    let request = client.request::<RefactoringPrepare>(params, cx);
    window
        .spawn(cx, async move |cx| {
            let result = request.await;
            cx.update(|window, cx| {
                let (session_id, data) = match result {
                    Ok(RefactoringPrepareResult::Ready { session_id, data }) => (session_id, data),
                    Ok(RefactoringPrepareResult::Error { error }) => {
                        show_error_toast::<RefactoringNotification>(&workspace, error, cx);
                        return;
                    }
                    Err(error) => {
                        show_error_toast::<RefactoringNotification>(
                            &workspace,
                            format!("Refactoring failed: {error:#}"),
                            cx,
                        );
                        return;
                    }
                };
                let editor = editor.and_then(|editor| editor.upgrade());
                workspace
                    .update(cx, |workspace, cx| {
                        show_refactoring_step(
                            workspace, client, session_id, data, editor, window, cx,
                        )
                    })
                    .ok();
            })
        })
        .detach_and_log_err(cx);
}

/// Opens the modal or chooser presenting one step of a prepared refactoring session.
pub fn show_refactoring_step(
    workspace: &mut Workspace,
    client: RoverClient,
    session_id: String,
    data: RefactoringPrepareData,
    editor: Option<Entity<Editor>>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match data {
        RefactoringPrepareData::ChangeSignature(data) => {
            ChangeSignatureModal::toggle(workspace, client, session_id, data, window, cx)
        }
        RefactoringPrepareData::ExtractFunction(data) => {
            ExtractFunctionModal::toggle(workspace, client, session_id, data, window, cx)
        }
        RefactoringPrepareData::Inline(data) => {
            InlineRefactoringModal::toggle(workspace, client, session_id, data, window, cx)
        }
        RefactoringPrepareData::MoveItems(data) => {
            MoveTopLevelItemsModal::toggle(workspace, client, session_id, data, window, cx)
        }
        RefactoringPrepareData::MoveFiles(data) => {
            MoveFilesModal::toggle(workspace, client, session_id, data, window, cx)
        }
        RefactoringPrepareData::ExtractTrait(data) => {
            ExtractTraitModal::toggle(workspace, client, session_id, data, editor, window, cx)
        }
        RefactoringPrepareData::ExtractStructFields(data) => ExtractStructFieldsModal::toggle(
            workspace, client, session_id, data, editor, window, cx,
        ),
        RefactoringPrepareData::MemberChooser(data) => {
            MemberChooserModal::toggle(workspace, client, session_id, data, editor, window, cx)
        }
        RefactoringPrepareData::ExpressionChooser(data) => match editor {
            Some(editor) => ExpressionChooserPopover::show(
                workspace, client, session_id, data, editor, window, cx,
            ),
            None => show_error_toast::<RefactoringNotification>(
                &workspace.weak_handle(),
                "The refactoring needs an open editor",
                cx,
            ),
        },
        RefactoringPrepareData::CargoNewCrate(data) => {
            show_new_crate_modal(workspace, PathBuf::from(data.parent_dir), window, cx)
        }
    }
}
