//! Request handlers: they translate LSP requests into calls of the engine through
//! [`EngineHooks`] and the results back into LSP responses.
//!
//! The engine passes of `rover-ide` and `rover-toml` are plugged in by implementing
//! [`EngineHooks`]; every hook defaults to an empty answer, so a server without an engine still
//! answers every request gracefully.

use std::fmt;
use std::sync::Arc;

use anyhow::anyhow;
use lsp_types as lsp;
use lsp_types::request as req;
use rover_base::ids::FileId;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_db::edit::WorkspaceEdit;
use rover_db::{DbSnapshot, RoverDb};
use rover_ide::framework::{
    Annotation, CodeVisionEntry, FilePosition, FileRange, FoldingDescriptor, HighlightRange,
    InlayHint, NavigationTarget, ParameterInfo, StructureViewElement, UsageInfo,
};
use rover_syntax::text_edit::TextEdit;
use serde_json::Value;

use crate::convert;
use crate::protocol::{
    self, CargoRefresh, CargoRefreshParams, CargoRefreshResult, CargoWorkspace,
    CargoWorkspaceParams, CargoWorkspaceResult, EditActionResult, ExpandMacro, ExpandMacroParams,
    ExpandedMacro, ExternalDocs, ExternalDocsUrls, GotoSuper, GotoSuperResult, JoinLines,
    JoinLinesParams, MacroExpansion, MoveDirection, MoveStatement, MoveStatementParams,
    ParentModule, RefactoringApply, RefactoringApplyParams, RefactoringApplyResult,
    RefactoringKind, RefactoringPrepare, RefactoringPrepareParams, RefactoringPrepareResult,
    RefactoringStatus, RefactoringUserInput, RefactoringValidate, RefactoringValidateParams,
    RefactoringValidateResult, RoverExpandMacro, RoverExpandMacroParams, Runnable, Runnables,
    RunnablesParams, SsrMatch, SsrPredefined, SsrPredefinedParams, SsrPredefinedResult, SsrReplace,
    SsrReplaceParams, SsrReplaceResult, SsrSearch, SsrSearchParams, SsrSearchResult, SsrTemplate,
    SurroundWithApply, SurroundWithApplyParams, SurroundWithList, SurroundWithListParams,
    SurroundWithListResult, Surrounder,
};
use crate::sandbox::Sandbox;
use crate::server::{ClientConfig, Notifier, RequestDispatcher};
use crate::transport::error_code;

/// Hover information of an element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverResult {
    /// The range the information is about, highlighted by the editor.
    pub range: Option<TextRange>,
    pub markdown: String,
}

/// A call of the call hierarchy: the caller or callee and the ranges of the calls, in the file
/// of the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallHierarchyCall {
    pub target: NavigationTarget,
    pub ranges: Vec<TextRange>,
}

/// An edit computed by an editing action together with the selection after it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceChange {
    pub edit: WorkspaceEdit,
    /// A range in the edited text of its file.
    pub selection: Option<FileRange>,
}

/// The outcome of applying a refactoring session.
#[derive(Debug, Clone, PartialEq)]
pub struct RefactoringOutcome {
    pub result: RefactoringApplyResult,
    /// Applied by the editor before the result is reported.
    pub edit: Option<WorkspaceEdit>,
}

/// A match of a structural search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrFound {
    pub id: String,
    pub range: FileRange,
}

/// The entry points of the engine used by the server. Every hook runs on a worker thread with a
/// snapshot of the database, except the ones receiving `&Arc<RoverDb>`, which run on the main
/// loop and may start background work, and the ones receiving a [`Sandbox`], which run on a
/// worker thread while no other message is handled and may edit the database through it.
#[allow(unused_variables)]
pub trait EngineHooks: Send + Sync + 'static {
    /// The client finished initialization; the place to start loading the Cargo projects of
    /// the workspace folders.
    fn initialized(
        &self,
        db: &Arc<RoverDb>,
        workspace_roots: &[VfsPath],
        initialization_options: Option<&Value>,
        notifier: &Notifier,
    ) {
    }

    fn workspace_folders_changed(&self, db: &Arc<RoverDb>, workspace_roots: &[VfsPath]) {}

    /// The highlighted problems of a file: annotator and inspection results.
    fn diagnostics(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<Annotation> {
        Vec::new()
    }

    fn completion(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        context: Option<&lsp::CompletionContext>,
    ) -> Option<lsp::CompletionResponse> {
        None
    }

    fn resolve_completion(
        &self,
        sandbox: &Sandbox,
        item: lsp::CompletionItem,
        snippets: bool,
    ) -> lsp::CompletionItem {
        item
    }

    fn hover(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Option<HoverResult> {
        None
    }

    fn signature_help(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Option<ParameterInfo> {
        None
    }

    fn goto_definition(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        Vec::new()
    }

    /// Where the element at `position` is declared; its definition unless the language
    /// separates the two.
    fn goto_declaration(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        self.goto_definition(db, position)
    }

    fn goto_type_definition(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        Vec::new()
    }

    fn goto_implementation(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        Vec::new()
    }

    fn find_usages(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        include_declaration: bool,
    ) -> Vec<UsageInfo> {
        Vec::new()
    }

    /// Usages of the element at `position` in its own file.
    fn highlight_usages(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<UsageInfo> {
        Vec::new()
    }

    fn structure_view(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<StructureViewElement> {
        Vec::new()
    }

    fn workspace_symbols(&self, db: &DbSnapshot<'_>, query: &str) -> Vec<NavigationTarget> {
        Vec::new()
    }

    /// Quick fixes, intentions and refactorings available in `range`.
    fn code_actions(
        &self,
        db: &DbSnapshot<'_>,
        range: FileRange,
        context: &lsp::CodeActionContext,
    ) -> Vec<lsp::CodeActionOrCommand> {
        Vec::new()
    }

    fn resolve_code_action(&self, sandbox: &Sandbox, action: lsp::CodeAction) -> lsp::CodeAction {
        action
    }

    fn code_vision(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<CodeVisionEntry> {
        Vec::new()
    }

    /// Reformats the file, or only `range` of it.
    fn format(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        range: Option<TextRange>,
    ) -> Option<TextEdit> {
        None
    }

    fn on_type_formatting(
        &self,
        sandbox: &Sandbox,
        position: FilePosition,
        typed: char,
    ) -> Option<TextEdit> {
        None
    }

    /// The range of the name to rename, `Err` with a message if the element cannot be renamed.
    fn prepare_rename(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Result<Option<TextRange>, String> {
        Ok(None)
    }

    fn rename(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        new_name: &str,
    ) -> Result<WorkspaceEdit, String> {
        Err("Nothing to rename here".to_owned())
    }

    fn folding(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<FoldingDescriptor> {
        Vec::new()
    }

    /// The ranges extend selection goes through from `position`, the innermost first.
    fn selection_ranges(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<TextRange> {
        Vec::new()
    }

    fn highlighting(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        range: Option<TextRange>,
    ) -> Vec<HighlightRange> {
        Vec::new()
    }

    fn inlay_hints(&self, db: &DbSnapshot<'_>, range: FileRange) -> Vec<InlayHint> {
        Vec::new()
    }

    fn call_hierarchy_targets(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        Vec::new()
    }

    /// The callers of the function at `position`.
    fn incoming_calls(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<CallHierarchyCall> {
        Vec::new()
    }

    /// The callees of the function at `position`; the call ranges are in its file.
    fn outgoing_calls(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<CallHierarchyCall> {
        Vec::new()
    }

    fn execute_command(
        &self,
        db: &DbSnapshot<'_>,
        command: &str,
        arguments: &[Value],
    ) -> anyhow::Result<Option<Value>> {
        Ok(None)
    }

    fn expand_macro(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Option<ExpandedMacro> {
        None
    }

    fn parent_module(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<NavigationTarget> {
        Vec::new()
    }

    fn external_docs(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Option<ExternalDocsUrls> {
        None
    }

    /// Runnables of a file, or only those at `offset`.
    fn runnables(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        offset: Option<TextSize>,
    ) -> Vec<Runnable> {
        Vec::new()
    }

    fn run_flycheck(&self, db: &Arc<RoverDb>, file_id: Option<FileId>) {}

    fn cancel_flycheck(&self, db: &Arc<RoverDb>) {}

    fn clear_flycheck(&self, db: &Arc<RoverDb>) {}

    fn did_save(&self, db: &Arc<RoverDb>, file_id: FileId) {}

    fn rover_expand_macro(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        recursive: bool,
        step: Option<u32>,
    ) -> Option<MacroExpansion> {
        None
    }

    fn goto_super(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<NavigationTarget> {
        Vec::new()
    }

    fn join_lines(
        &self,
        sandbox: &Sandbox,
        file_id: FileId,
        ranges: &[TextRange],
    ) -> Option<SourceChange> {
        None
    }

    fn move_statement(
        &self,
        sandbox: &Sandbox,
        selection: FileRange,
        direction: MoveDirection,
    ) -> Option<SourceChange> {
        None
    }

    fn surrounders(&self, db: &DbSnapshot<'_>, selection: FileRange) -> Vec<Surrounder> {
        Vec::new()
    }

    fn surround_with(
        &self,
        sandbox: &Sandbox,
        selection: FileRange,
        surrounder_id: &str,
    ) -> Option<SourceChange> {
        None
    }

    fn prepare_refactoring(
        &self,
        db: &DbSnapshot<'_>,
        kind: RefactoringKind,
        selection: FileRange,
        files: &[FileId],
    ) -> RefactoringPrepareResult {
        RefactoringPrepareResult::NotApplicable {
            error: "The refactoring is not available here".to_owned(),
        }
    }

    fn validate_refactoring(
        &self,
        db: &DbSnapshot<'_>,
        session_id: &str,
        input: &RefactoringUserInput,
    ) -> RefactoringValidateResult {
        RefactoringValidateResult {
            valid: false,
            error: Some(format!("Unknown refactoring session `{session_id}`")),
            ..RefactoringValidateResult::default()
        }
    }

    fn apply_refactoring(
        &self,
        db: &DbSnapshot<'_>,
        session_id: &str,
        input: &RefactoringUserInput,
        force_ignore_conflicts: bool,
    ) -> RefactoringOutcome {
        RefactoringOutcome {
            result: RefactoringApplyResult::error(format!(
                "Unknown refactoring session `{session_id}`"
            )),
            edit: None,
        }
    }

    fn cargo_workspace(&self, db: &DbSnapshot<'_>) -> CargoWorkspaceResult {
        CargoWorkspaceResult::default()
    }

    /// Starts reloading the Cargo projects, or only the one of `manifest_path`.
    fn refresh_cargo(&self, db: &Arc<RoverDb>, manifest_path: Option<&str>) -> bool {
        false
    }

    fn ssr_templates(&self, db: &DbSnapshot<'_>) -> Vec<SsrTemplate> {
        Vec::new()
    }

    /// Matches of `pattern` in the workspace, or only in `file_id`; `Err` with a message if the
    /// pattern does not parse.
    fn ssr_search(
        &self,
        db: &DbSnapshot<'_>,
        pattern: &str,
        file_id: Option<FileId>,
    ) -> Result<Vec<SsrFound>, String> {
        Ok(Vec::new())
    }

    /// Replaces the given matches, returning the edit and the number of replaced matches.
    fn ssr_replace(
        &self,
        db: &DbSnapshot<'_>,
        search_pattern: &str,
        replace_pattern: &str,
        match_ids: &[String],
    ) -> Result<(WorkspaceEdit, u32), String> {
        Ok((WorkspaceEdit::new(), 0))
    }
}

/// Hooks without an engine: every request gets an empty answer.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoEngine;

impl EngineHooks for NoEngine {}

/// An error reported to the client with a specific code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspError {
    pub code: i32,
    pub message: String,
}

impl LspError {
    pub fn request_failed(message: impl Into<String>) -> LspError {
        LspError {
            code: error_code::REQUEST_FAILED,
            message: message.into(),
        }
    }
}

impl fmt::Display for LspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LspError {}

/// The result of a request that may edit the workspace: either an immediate result, or an
/// edit to apply through `workspace/applyEdit` first and the results to report depending on
/// whether the client applied it.
#[derive(Debug, Clone, PartialEq)]
pub enum Edited<T> {
    Immediate(T),
    ApplyEdit {
        edit: lsp::WorkspaceEdit,
        label: Option<String>,
        applied: T,
        rejected: T,
    },
}

/// What a handler running on a worker thread sees.
pub struct RequestContext<'a, 'db> {
    pub db: &'a DbSnapshot<'db>,
    pub hooks: &'a dyn EngineHooks,
    pub client: &'a ClientConfig,
}

impl RequestContext<'_, '_> {
    pub fn file_id(&self, url: &lsp::Url) -> anyhow::Result<FileId> {
        convert::file_id(self.db, url)
    }

    pub fn line_index(&self, file_id: FileId) -> anyhow::Result<Arc<LineIndex>> {
        convert::line_index(self.db, file_id)
    }

    pub fn file_position(
        &self,
        params: &lsp::TextDocumentPositionParams,
    ) -> anyhow::Result<FilePosition> {
        let file_id = self.file_id(&params.text_document.uri)?;
        let line_index = self.line_index(file_id)?;
        Ok(FilePosition {
            file_id,
            offset: convert::offset(&line_index, params.position),
        })
    }

    pub fn file_range(
        &self,
        document: &lsp::TextDocumentIdentifier,
        range: lsp::Range,
    ) -> anyhow::Result<FileRange> {
        let file_id = self.file_id(&document.uri)?;
        let line_index = self.line_index(file_id)?;
        Ok(FileRange {
            file_id,
            range: convert::text_range(&line_index, range)?,
        })
    }

    fn navigation_links(
        &self,
        targets: &[NavigationTarget],
    ) -> anyhow::Result<Vec<lsp::LocationLink>> {
        targets
            .iter()
            .map(|target| convert::location_link(self.db, None, target))
            .collect()
    }

    fn goto(
        &self,
        targets: &[NavigationTarget],
    ) -> anyhow::Result<Option<lsp::GotoDefinitionResponse>> {
        if targets.is_empty() {
            return Ok(None);
        }
        convert::goto_response(self.db, None, targets, self.client.link_support).map(Some)
    }
}

/// What a handler running exclusively sees.
pub struct ExclusiveContext<'a> {
    pub sandbox: &'a Sandbox,
    pub hooks: &'a dyn EngineHooks,
    pub client: &'a ClientConfig,
}

impl ExclusiveContext<'_> {
    fn db(&self) -> &RoverDb {
        self.sandbox.db()
    }

    pub fn file_id(&self, url: &lsp::Url) -> anyhow::Result<FileId> {
        convert::file_id(self.db(), url)
    }

    pub fn line_index(&self, file_id: FileId) -> anyhow::Result<Arc<LineIndex>> {
        convert::line_index(self.db(), file_id)
    }

    pub fn file_position(
        &self,
        params: &lsp::TextDocumentPositionParams,
    ) -> anyhow::Result<FilePosition> {
        let file_id = self.file_id(&params.text_document.uri)?;
        let line_index = self.line_index(file_id)?;
        Ok(FilePosition {
            file_id,
            offset: convert::offset(&line_index, params.position),
        })
    }

    pub fn file_range(
        &self,
        document: &lsp::TextDocumentIdentifier,
        range: lsp::Range,
    ) -> anyhow::Result<FileRange> {
        let file_id = self.file_id(&document.uri)?;
        let line_index = self.line_index(file_id)?;
        Ok(FileRange {
            file_id,
            range: convert::text_range(&line_index, range)?,
        })
    }

    /// The range `selection` has once `edit` is applied.
    fn range_after_edit(
        &self,
        edit: &WorkspaceEdit,
        selection: FileRange,
    ) -> anyhow::Result<lsp::Range> {
        let text = self
            .db()
            .file_text(selection.file_id)
            .ok_or_else(|| anyhow!("file {:?} has no text", selection.file_id))?;
        let line_index = match edit.text_edit(selection.file_id) {
            Some(text_edit) => LineIndex::new(&text_edit.try_apply(&text)?),
            None => LineIndex::new(&text),
        };
        Ok(convert::range(&line_index, selection.range))
    }

    fn source_change(
        &self,
        change: Option<SourceChange>,
    ) -> anyhow::Result<Edited<EditActionResult>> {
        let Some(change) = change else {
            return Ok(Edited::Immediate(EditActionResult::default()));
        };
        let selection = change
            .selection
            .map(|selection| self.range_after_edit(&change.edit, selection))
            .transpose()?;
        if change.edit.is_empty() {
            return Ok(Edited::Immediate(EditActionResult {
                applied: false,
                selection,
            }));
        }
        Ok(Edited::ApplyEdit {
            edit: convert::workspace_edit(self.db(), &change.edit)?,
            label: None,
            applied: EditActionResult {
                applied: true,
                selection,
            },
            rejected: EditActionResult::default(),
        })
    }
}

/// What a handler running on the main loop sees.
pub struct SyncContext<'a> {
    pub db: &'a Arc<RoverDb>,
    pub hooks: &'a dyn EngineHooks,
}

pub(crate) fn dispatch(dispatcher: &mut RequestDispatcher<'_>) {
    dispatcher
        .on::<req::Completion>(completion)
        .on_exclusive::<req::ResolveCompletionItem>(resolve_completion)
        .on::<req::HoverRequest>(hover)
        .on::<req::SignatureHelpRequest>(signature_help)
        .on::<req::GotoDefinition>(goto_definition)
        .on::<req::GotoDeclaration>(goto_declaration)
        .on::<req::GotoTypeDefinition>(goto_type_definition)
        .on::<req::GotoImplementation>(goto_implementation)
        .on::<req::References>(references)
        .on::<req::DocumentHighlightRequest>(document_highlight)
        .on::<req::DocumentSymbolRequest>(document_symbol)
        .on::<req::WorkspaceSymbolRequest>(workspace_symbol)
        .on::<req::CodeActionRequest>(code_action)
        .on_exclusive::<req::CodeActionResolveRequest>(resolve_code_action)
        .on::<req::CodeLensRequest>(code_lens)
        .on::<req::Formatting>(formatting)
        .on::<req::RangeFormatting>(range_formatting)
        .on_exclusive::<req::OnTypeFormatting>(on_type_formatting)
        .on::<req::PrepareRenameRequest>(prepare_rename)
        .on::<req::Rename>(rename)
        .on::<req::FoldingRangeRequest>(folding_range)
        .on::<req::SelectionRangeRequest>(selection_range)
        .on::<req::SemanticTokensFullRequest>(semantic_tokens_full)
        .on::<req::SemanticTokensRangeRequest>(semantic_tokens_range)
        .on::<req::InlayHintRequest>(inlay_hint)
        .on::<req::CallHierarchyPrepare>(call_hierarchy_prepare)
        .on::<req::CallHierarchyIncomingCalls>(incoming_calls)
        .on::<req::CallHierarchyOutgoingCalls>(outgoing_calls)
        .on::<req::ExecuteCommand>(execute_command)
        .on::<ExpandMacro>(expand_macro)
        .on::<ParentModule>(parent_module)
        .on::<ExternalDocs>(external_docs)
        .on::<Runnables>(runnables)
        .on::<RoverExpandMacro>(rover_expand_macro)
        .on::<GotoSuper>(goto_super)
        .on_exclusive_edit::<JoinLines>(join_lines)
        .on_exclusive_edit::<MoveStatement>(move_statement)
        .on::<SurroundWithList>(surround_with_list)
        .on_exclusive_edit::<SurroundWithApply>(surround_with_apply)
        .on::<RefactoringPrepare>(refactoring_prepare)
        .on::<RefactoringValidate>(refactoring_validate)
        .on_edit::<RefactoringApply>(refactoring_apply)
        .on::<CargoWorkspace>(cargo_workspace)
        .on_sync::<CargoRefresh>(cargo_refresh)
        .on::<SsrPredefined>(ssr_predefined)
        .on::<SsrSearch>(ssr_search)
        .on_edit::<SsrReplace>(ssr_replace)
        .finish();
}

/// The client command running a runnable, handled by the editor.
pub const RUN_SINGLE_COMMAND: &str = "rust-analyzer.runSingle";

type Handled<R> = anyhow::Result<<R as lsp::request::Request>::Result>;

fn completion(
    cx: &RequestContext<'_, '_>,
    params: lsp::CompletionParams,
) -> Handled<req::Completion> {
    let position = cx.file_position(&params.text_document_position)?;
    Ok(cx
        .hooks
        .completion(cx.db, position, params.context.as_ref()))
}

fn resolve_completion(
    cx: &ExclusiveContext<'_>,
    item: lsp::CompletionItem,
) -> Handled<req::ResolveCompletionItem> {
    Ok(cx
        .hooks
        .resolve_completion(cx.sandbox, item, cx.client.snippet_support))
}

fn hover(cx: &RequestContext<'_, '_>, params: lsp::HoverParams) -> Handled<req::HoverRequest> {
    let position = cx.file_position(&params.text_document_position_params)?;
    let Some(result) = cx.hooks.hover(cx.db, position) else {
        return Ok(None);
    };
    let line_index = cx.line_index(position.file_id)?;
    Ok(Some(lsp::Hover {
        contents: lsp::HoverContents::Markup(lsp::MarkupContent {
            kind: lsp::MarkupKind::Markdown,
            value: result.markdown,
        }),
        range: result.range.map(|range| convert::range(&line_index, range)),
    }))
}

fn signature_help(
    cx: &RequestContext<'_, '_>,
    params: lsp::SignatureHelpParams,
) -> Handled<req::SignatureHelpRequest> {
    let position = cx.file_position(&params.text_document_position_params)?;
    Ok(cx
        .hooks
        .signature_help(cx.db, position)
        .filter(|info| !info.items.is_empty())
        .map(|info| convert::signature_help(&info)))
}

fn goto_definition(
    cx: &RequestContext<'_, '_>,
    params: lsp::GotoDefinitionParams,
) -> Handled<req::GotoDefinition> {
    let position = cx.file_position(&params.text_document_position_params)?;
    cx.goto(&cx.hooks.goto_definition(cx.db, position))
}

fn goto_declaration(
    cx: &RequestContext<'_, '_>,
    params: lsp::GotoDefinitionParams,
) -> Handled<req::GotoDeclaration> {
    let position = cx.file_position(&params.text_document_position_params)?;
    cx.goto(&cx.hooks.goto_declaration(cx.db, position))
}

fn goto_type_definition(
    cx: &RequestContext<'_, '_>,
    params: lsp::GotoDefinitionParams,
) -> Handled<req::GotoTypeDefinition> {
    let position = cx.file_position(&params.text_document_position_params)?;
    cx.goto(&cx.hooks.goto_type_definition(cx.db, position))
}

fn goto_implementation(
    cx: &RequestContext<'_, '_>,
    params: lsp::GotoDefinitionParams,
) -> Handled<req::GotoImplementation> {
    let position = cx.file_position(&params.text_document_position_params)?;
    cx.goto(&cx.hooks.goto_implementation(cx.db, position))
}

fn references(
    cx: &RequestContext<'_, '_>,
    params: lsp::ReferenceParams,
) -> Handled<req::References> {
    let position = cx.file_position(&params.text_document_position)?;
    let usages = cx
        .hooks
        .find_usages(cx.db, position, params.context.include_declaration);
    if usages.is_empty() {
        return Ok(None);
    }
    usages
        .iter()
        .map(|usage| {
            convert::location(
                cx.db,
                FileRange {
                    file_id: usage.file_id,
                    range: usage.range,
                },
            )
        })
        .collect::<anyhow::Result<_>>()
        .map(Some)
}

fn document_highlight(
    cx: &RequestContext<'_, '_>,
    params: lsp::DocumentHighlightParams,
) -> Handled<req::DocumentHighlightRequest> {
    let position = cx.file_position(&params.text_document_position_params)?;
    let line_index = cx.line_index(position.file_id)?;
    let highlights: Vec<_> = cx
        .hooks
        .highlight_usages(cx.db, position)
        .iter()
        .filter(|usage| usage.file_id == position.file_id)
        .map(|usage| convert::document_highlight(&line_index, usage))
        .collect();
    Ok((!highlights.is_empty()).then_some(highlights))
}

fn flat_symbols(
    uri: &lsp::Url,
    symbols: Vec<lsp::DocumentSymbol>,
    container: Option<&str>,
    out: &mut Vec<lsp::SymbolInformation>,
) {
    for symbol in symbols {
        #[allow(deprecated)]
        out.push(lsp::SymbolInformation {
            name: symbol.name.clone(),
            kind: symbol.kind,
            tags: symbol.tags,
            deprecated: None,
            location: lsp::Location::new(uri.clone(), symbol.range),
            container_name: container.map(str::to_owned),
        });
        if let Some(children) = symbol.children {
            flat_symbols(uri, children, Some(&symbol.name), out);
        }
    }
}

fn document_symbol(
    cx: &RequestContext<'_, '_>,
    params: lsp::DocumentSymbolParams,
) -> Handled<req::DocumentSymbolRequest> {
    let uri = params.text_document.uri;
    let file_id = cx.file_id(&uri)?;
    let line_index = cx.line_index(file_id)?;
    let symbols: Vec<_> = cx
        .hooks
        .structure_view(cx.db, file_id)
        .iter()
        .map(|element| convert::document_symbol(&line_index, element))
        .collect();
    if cx.client.hierarchical_document_symbols {
        return Ok(Some(lsp::DocumentSymbolResponse::Nested(symbols)));
    }
    let mut flat = Vec::new();
    flat_symbols(&uri, symbols, None, &mut flat);
    Ok(Some(lsp::DocumentSymbolResponse::Flat(flat)))
}

fn workspace_symbol(
    cx: &RequestContext<'_, '_>,
    params: lsp::WorkspaceSymbolParams,
) -> Handled<req::WorkspaceSymbolRequest> {
    let symbols = cx
        .hooks
        .workspace_symbols(cx.db, &params.query)
        .iter()
        .map(|target| convert::workspace_symbol(cx.db, target))
        .collect::<anyhow::Result<_>>()?;
    Ok(Some(lsp::WorkspaceSymbolResponse::Nested(symbols)))
}

fn code_action(
    cx: &RequestContext<'_, '_>,
    params: lsp::CodeActionParams,
) -> Handled<req::CodeActionRequest> {
    let range = cx.file_range(&params.text_document, params.range)?;
    let actions = cx.hooks.code_actions(cx.db, range, &params.context);
    Ok((!actions.is_empty()).then_some(actions))
}

fn resolve_code_action(
    cx: &ExclusiveContext<'_>,
    action: lsp::CodeAction,
) -> Handled<req::CodeActionResolveRequest> {
    Ok(cx.hooks.resolve_code_action(cx.sandbox, action))
}

fn code_lens(
    cx: &RequestContext<'_, '_>,
    params: lsp::CodeLensParams,
) -> Handled<req::CodeLensRequest> {
    let uri = params.text_document.uri;
    let file_id = cx.file_id(&uri)?;
    let line_index = cx.line_index(file_id)?;
    let mut lenses: Vec<lsp::CodeLens> = cx
        .hooks
        .runnables(cx.db, file_id, None)
        .into_iter()
        .filter_map(|runnable| {
            let range = runnable.location.as_ref()?.target_selection_range;
            Some(lsp::CodeLens {
                range,
                command: Some(lsp::Command::new(
                    format!("▶ {}", runnable.label),
                    RUN_SINGLE_COMMAND.to_owned(),
                    Some(vec![serde_json::to_value(&runnable).ok()?]),
                )),
                data: None,
            })
        })
        .collect();
    for entry in cx.hooks.code_vision(cx.db, file_id) {
        lenses.push(convert::code_lens(cx.db, &line_index, &uri, &entry)?);
    }
    Ok(Some(lenses))
}

fn formatting_edits(
    cx: &RequestContext<'_, '_>,
    file_id: FileId,
    edit: Option<TextEdit>,
) -> anyhow::Result<Option<Vec<lsp::TextEdit>>> {
    let Some(edit) = edit.filter(|edit| !edit.is_empty()) else {
        return Ok(None);
    };
    let line_index = cx.line_index(file_id)?;
    Ok(Some(convert::text_edits(&line_index, &edit)))
}

fn formatting(
    cx: &RequestContext<'_, '_>,
    params: lsp::DocumentFormattingParams,
) -> Handled<req::Formatting> {
    let file_id = cx.file_id(&params.text_document.uri)?;
    formatting_edits(cx, file_id, cx.hooks.format(cx.db, file_id, None))
}

fn range_formatting(
    cx: &RequestContext<'_, '_>,
    params: lsp::DocumentRangeFormattingParams,
) -> Handled<req::RangeFormatting> {
    let range = cx.file_range(&params.text_document, params.range)?;
    formatting_edits(
        cx,
        range.file_id,
        cx.hooks.format(cx.db, range.file_id, Some(range.range)),
    )
}

fn on_type_formatting(
    cx: &ExclusiveContext<'_>,
    params: lsp::DocumentOnTypeFormattingParams,
) -> Handled<req::OnTypeFormatting> {
    let position = cx.file_position(&params.text_document_position)?;
    let Some(typed) = params.ch.chars().next() else {
        return Ok(None);
    };
    let Some(edit) = cx
        .hooks
        .on_type_formatting(cx.sandbox, position, typed)
        .filter(|edit| !edit.is_empty())
    else {
        return Ok(None);
    };
    let line_index = cx.line_index(position.file_id)?;
    Ok(Some(convert::text_edits(&line_index, &edit)))
}

fn prepare_rename(
    cx: &RequestContext<'_, '_>,
    params: lsp::TextDocumentPositionParams,
) -> Handled<req::PrepareRenameRequest> {
    let position = cx.file_position(&params)?;
    let range = cx
        .hooks
        .prepare_rename(cx.db, position)
        .map_err(LspError::request_failed)?;
    let Some(range) = range else {
        return Ok(None);
    };
    let line_index = cx.line_index(position.file_id)?;
    Ok(Some(lsp::PrepareRenameResponse::Range(convert::range(
        &line_index,
        range,
    ))))
}

fn rename(cx: &RequestContext<'_, '_>, params: lsp::RenameParams) -> Handled<req::Rename> {
    let position = cx.file_position(&params.text_document_position)?;
    let edit = cx
        .hooks
        .rename(cx.db, position, &params.new_name)
        .map_err(LspError::request_failed)?;
    convert::workspace_edit(cx.db, &edit).map(Some)
}

fn folding_range(
    cx: &RequestContext<'_, '_>,
    params: lsp::FoldingRangeParams,
) -> Handled<req::FoldingRangeRequest> {
    let file_id = cx.file_id(&params.text_document.uri)?;
    let line_index = cx.line_index(file_id)?;
    let ranges = cx
        .hooks
        .folding(cx.db, file_id)
        .iter()
        .map(|descriptor| {
            convert::folding_range(&line_index, descriptor, cx.client.line_folding_only)
        })
        .collect();
    Ok(Some(ranges))
}

fn selection_range(
    cx: &RequestContext<'_, '_>,
    params: lsp::SelectionRangeParams,
) -> Handled<req::SelectionRangeRequest> {
    let file_id = cx.file_id(&params.text_document.uri)?;
    let line_index = cx.line_index(file_id)?;
    let ranges = params
        .positions
        .into_iter()
        .map(|position| {
            let offset = convert::offset(&line_index, position);
            let ranges = cx
                .hooks
                .selection_ranges(cx.db, FilePosition { file_id, offset });
            convert::selection_range(&line_index, &ranges).unwrap_or(lsp::SelectionRange {
                range: lsp::Range::new(position, position),
                parent: None,
            })
        })
        .collect();
    Ok(Some(ranges))
}

fn semantic_tokens_full(
    cx: &RequestContext<'_, '_>,
    params: lsp::SemanticTokensParams,
) -> Handled<req::SemanticTokensFullRequest> {
    let file_id = cx.file_id(&params.text_document.uri)?;
    let line_index = cx.line_index(file_id)?;
    let highlights = cx.hooks.highlighting(cx.db, file_id, None);
    Ok(Some(
        convert::semantic_tokens(&line_index, highlights).into(),
    ))
}

fn semantic_tokens_range(
    cx: &RequestContext<'_, '_>,
    params: lsp::SemanticTokensRangeParams,
) -> Handled<req::SemanticTokensRangeRequest> {
    let range = cx.file_range(&params.text_document, params.range)?;
    let line_index = cx.line_index(range.file_id)?;
    let highlights = cx
        .hooks
        .highlighting(cx.db, range.file_id, Some(range.range));
    Ok(Some(
        convert::semantic_tokens(&line_index, highlights).into(),
    ))
}

fn inlay_hint(
    cx: &RequestContext<'_, '_>,
    params: lsp::InlayHintParams,
) -> Handled<req::InlayHintRequest> {
    let range = cx.file_range(&params.text_document, params.range)?;
    let line_index = cx.line_index(range.file_id)?;
    cx.hooks
        .inlay_hints(cx.db, range)
        .iter()
        .map(|hint| convert::inlay_hint(cx.db, &line_index, hint))
        .collect::<anyhow::Result<_>>()
        .map(Some)
}

fn call_hierarchy_prepare(
    cx: &RequestContext<'_, '_>,
    params: lsp::CallHierarchyPrepareParams,
) -> Handled<req::CallHierarchyPrepare> {
    let position = cx.file_position(&params.text_document_position_params)?;
    let items: Vec<_> = cx
        .hooks
        .call_hierarchy_targets(cx.db, position)
        .iter()
        .map(|target| convert::call_hierarchy_item(cx.db, target))
        .collect::<anyhow::Result<_>>()?;
    Ok((!items.is_empty()).then_some(items))
}

fn call_hierarchy_position(
    cx: &RequestContext<'_, '_>,
    item: &lsp::CallHierarchyItem,
) -> anyhow::Result<FilePosition> {
    cx.file_position(&lsp::TextDocumentPositionParams::new(
        lsp::TextDocumentIdentifier::new(item.uri.clone()),
        item.selection_range.start,
    ))
}

fn call_ranges(
    cx: &RequestContext<'_, '_>,
    file_id: FileId,
    ranges: &[TextRange],
) -> anyhow::Result<Vec<lsp::Range>> {
    let line_index = cx.line_index(file_id)?;
    Ok(ranges
        .iter()
        .map(|range| convert::range(&line_index, *range))
        .collect())
}

fn incoming_calls(
    cx: &RequestContext<'_, '_>,
    params: lsp::CallHierarchyIncomingCallsParams,
) -> Handled<req::CallHierarchyIncomingCalls> {
    let position = call_hierarchy_position(cx, &params.item)?;
    cx.hooks
        .incoming_calls(cx.db, position)
        .iter()
        .map(|call| {
            Ok(lsp::CallHierarchyIncomingCall {
                from: convert::call_hierarchy_item(cx.db, &call.target)?,
                from_ranges: call_ranges(cx, call.target.file_id, &call.ranges)?,
            })
        })
        .collect::<anyhow::Result<_>>()
        .map(Some)
}

fn outgoing_calls(
    cx: &RequestContext<'_, '_>,
    params: lsp::CallHierarchyOutgoingCallsParams,
) -> Handled<req::CallHierarchyOutgoingCalls> {
    let position = call_hierarchy_position(cx, &params.item)?;
    cx.hooks
        .outgoing_calls(cx.db, position)
        .iter()
        .map(|call| {
            Ok(lsp::CallHierarchyOutgoingCall {
                to: convert::call_hierarchy_item(cx.db, &call.target)?,
                from_ranges: call_ranges(cx, position.file_id, &call.ranges)?,
            })
        })
        .collect::<anyhow::Result<_>>()
        .map(Some)
}

fn execute_command(
    cx: &RequestContext<'_, '_>,
    params: lsp::ExecuteCommandParams,
) -> Handled<req::ExecuteCommand> {
    cx.hooks
        .execute_command(cx.db, &params.command, &params.arguments)
}

fn expand_macro(cx: &RequestContext<'_, '_>, params: ExpandMacroParams) -> Handled<ExpandMacro> {
    let position = cx.file_position(&lsp::TextDocumentPositionParams::new(
        params.text_document,
        params.position,
    ))?;
    Ok(cx.hooks.expand_macro(cx.db, position))
}

fn parent_module(
    cx: &RequestContext<'_, '_>,
    params: lsp::TextDocumentPositionParams,
) -> Handled<ParentModule> {
    let position = cx.file_position(&params)?;
    let targets = cx.hooks.parent_module(cx.db, position);
    if targets.is_empty() {
        return Ok(None);
    }
    cx.navigation_links(&targets).map(Some)
}

fn external_docs(
    cx: &RequestContext<'_, '_>,
    params: lsp::TextDocumentPositionParams,
) -> Handled<ExternalDocs> {
    let position = cx.file_position(&params)?;
    Ok(cx.hooks.external_docs(cx.db, position))
}

fn runnables(cx: &RequestContext<'_, '_>, params: RunnablesParams) -> Handled<Runnables> {
    let file_id = cx.file_id(&params.text_document.uri)?;
    let line_index = cx.line_index(file_id)?;
    let offset = params
        .position
        .map(|position| convert::offset(&line_index, position));
    Ok(cx.hooks.runnables(cx.db, file_id, offset))
}

fn rover_expand_macro(
    cx: &RequestContext<'_, '_>,
    params: RoverExpandMacroParams,
) -> Handled<RoverExpandMacro> {
    let position = cx.file_position(&lsp::TextDocumentPositionParams::new(
        params.text_document,
        params.position,
    ))?;
    Ok(cx
        .hooks
        .rover_expand_macro(cx.db, position, params.recursive, params.step))
}

fn goto_super(
    cx: &RequestContext<'_, '_>,
    params: lsp::TextDocumentPositionParams,
) -> Handled<GotoSuper> {
    let position = cx.file_position(&params)?;
    let targets = cx.hooks.goto_super(cx.db, position);
    Ok(GotoSuperResult {
        locations: cx.navigation_links(&targets)?,
    })
}

fn join_lines(
    cx: &ExclusiveContext<'_>,
    params: JoinLinesParams,
) -> anyhow::Result<Edited<EditActionResult>> {
    let file_id = cx.file_id(&params.text_document.uri)?;
    let line_index = cx.line_index(file_id)?;
    let ranges = params
        .ranges
        .into_iter()
        .map(|range| convert::text_range(&line_index, range))
        .collect::<anyhow::Result<Vec<_>>>()?;
    cx.source_change(cx.hooks.join_lines(cx.sandbox, file_id, &ranges))
}

fn move_statement(
    cx: &ExclusiveContext<'_>,
    params: MoveStatementParams,
) -> anyhow::Result<Edited<EditActionResult>> {
    let selection = cx.file_range(&params.text_document, params.selection)?;
    cx.source_change(
        cx.hooks
            .move_statement(cx.sandbox, selection, params.direction),
    )
}

fn surround_with_list(
    cx: &RequestContext<'_, '_>,
    params: SurroundWithListParams,
) -> Handled<SurroundWithList> {
    let selection = cx.file_range(&params.text_document, params.selection)?;
    Ok(SurroundWithListResult {
        items: cx.hooks.surrounders(cx.db, selection),
    })
}

fn surround_with_apply(
    cx: &ExclusiveContext<'_>,
    params: SurroundWithApplyParams,
) -> anyhow::Result<Edited<EditActionResult>> {
    let selection = cx.file_range(&params.text_document, params.selection)?;
    cx.source_change(
        cx.hooks
            .surround_with(cx.sandbox, selection, &params.surrounder_id),
    )
}

fn refactoring_prepare(
    cx: &RequestContext<'_, '_>,
    params: RefactoringPrepareParams,
) -> Handled<RefactoringPrepare> {
    let selection = cx.file_range(&params.text_document, params.selection)?;
    let files = params
        .file_uris
        .iter()
        .map(|uri| cx.file_id(uri))
        .collect::<anyhow::Result<Vec<_>>>()?;
    Ok(cx
        .hooks
        .prepare_refactoring(cx.db, params.kind, selection, &files))
}

fn refactoring_validate(
    cx: &RequestContext<'_, '_>,
    params: RefactoringValidateParams,
) -> Handled<RefactoringValidate> {
    Ok(cx
        .hooks
        .validate_refactoring(cx.db, &params.session_id, &params.input))
}

fn refactoring_apply(
    cx: &RequestContext<'_, '_>,
    params: RefactoringApplyParams,
) -> anyhow::Result<Edited<RefactoringApplyResult>> {
    let RefactoringOutcome { result, edit } = cx.hooks.apply_refactoring(
        cx.db,
        &params.session_id,
        &params.input,
        params.force_ignore_conflicts,
    );
    let edit = edit.filter(|edit| !edit.is_empty());
    match edit {
        Some(edit) if result.status == RefactoringStatus::Applied => Ok(Edited::ApplyEdit {
            edit: convert::workspace_edit(cx.db, &edit)?,
            label: None,
            applied: result,
            rejected: RefactoringApplyResult::error("The editor did not apply the refactoring"),
        }),
        _ => Ok(Edited::Immediate(result)),
    }
}

fn cargo_workspace(
    cx: &RequestContext<'_, '_>,
    _params: CargoWorkspaceParams,
) -> Handled<CargoWorkspace> {
    Ok(cx.hooks.cargo_workspace(cx.db))
}

fn cargo_refresh(cx: &SyncContext<'_>, params: CargoRefreshParams) -> Handled<CargoRefresh> {
    Ok(CargoRefreshResult {
        started: cx
            .hooks
            .refresh_cargo(cx.db, params.manifest_path.as_deref()),
    })
}

fn ssr_predefined(
    cx: &RequestContext<'_, '_>,
    _params: SsrPredefinedParams,
) -> Handled<SsrPredefined> {
    Ok(SsrPredefinedResult {
        templates: cx.hooks.ssr_templates(cx.db),
    })
}

fn ssr_match(cx: &RequestContext<'_, '_>, found: SsrFound) -> anyhow::Result<SsrMatch> {
    let text = cx
        .db
        .file_text(found.range.file_id)
        .ok_or_else(|| anyhow!("file {:?} has no text", found.range.file_id))?;
    let line_index = cx.line_index(found.range.file_id)?;
    let range = convert::range(&line_index, found.range.range);
    let preview_line = line_index
        .line_range(range.start.line)
        .map(|line| text[line].trim_end_matches(['\r', '\n']).to_owned())
        .unwrap_or_default();
    Ok(SsrMatch {
        id: found.id,
        uri: convert::file_url(cx.db, found.range.file_id)?,
        range,
        preview_line,
        line_number: range.start.line + 1,
    })
}

fn ssr_search(cx: &RequestContext<'_, '_>, params: SsrSearchParams) -> Handled<SsrSearch> {
    let file_id = match (params.scope, &params.text_document) {
        (protocol::SsrScope::CurrentFile, Some(document)) => Some(cx.file_id(&document.uri)?),
        (protocol::SsrScope::CurrentFile, None) => {
            return Err(LspError {
                code: error_code::INVALID_PARAMS,
                message: "searching the current file requires `textDocument`".to_owned(),
            }
            .into());
        }
        (protocol::SsrScope::Workspace, _) => None,
    };
    match cx.hooks.ssr_search(cx.db, &params.search_pattern, file_id) {
        Ok(found) => Ok(SsrSearchResult {
            matches: found
                .into_iter()
                .map(|found| ssr_match(cx, found))
                .collect::<anyhow::Result<_>>()?,
            parse_error: None,
        }),
        Err(parse_error) => Ok(SsrSearchResult {
            matches: Vec::new(),
            parse_error: Some(parse_error),
        }),
    }
}

fn ssr_replace(
    cx: &RequestContext<'_, '_>,
    params: SsrReplaceParams,
) -> anyhow::Result<Edited<SsrReplaceResult>> {
    let replaced = cx.hooks.ssr_replace(
        cx.db,
        &params.search_pattern,
        &params.replace_pattern,
        &params.match_ids,
    );
    match replaced {
        Ok((edit, replaced_count)) if !edit.is_empty() => Ok(Edited::ApplyEdit {
            edit: convert::workspace_edit(cx.db, &edit)?,
            label: Some("Structural replace".to_owned()),
            applied: SsrReplaceResult {
                replaced_count,
                parse_error: None,
            },
            rejected: SsrReplaceResult::default(),
        }),
        Ok(_) => Ok(Edited::Immediate(SsrReplaceResult::default())),
        Err(parse_error) => Ok(Edited::Immediate(SsrReplaceResult {
            replaced_count: 0,
            parse_error: Some(parse_error),
        })),
    }
}
