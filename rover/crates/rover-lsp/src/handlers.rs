//! Request handlers: they translate LSP requests into calls of the engine through
//! [`EngineHooks`] and the results back into LSP responses.
//!
//! The engine passes of `rover-ide` and `rover-toml` are plugged in by implementing
//! [`EngineHooks`]; every hook defaults to an empty answer, so a server without an engine still
//! answers every request gracefully.

pub mod cargo;
pub mod console;
pub mod creation;
pub mod refactoring;
pub mod ssr;

use std::fmt;
use std::sync::Arc;

use anyhow::anyhow;
use lsp_types as lsp;
use lsp_types::request as req;
use rover_base::cancel::CancellationToken;
use rover_base::ids::FileId;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_db::edit::WorkspaceEdit;
use rover_db::{DbSnapshot, RoverDb};
use rover_ide::framework::{
    Annotation, CodeVisionEntry, FilePosition, FileRange, FoldingDescriptor, HighlightRange,
    InlayHint, NavigationTarget, ParameterInfo, StructureViewElement, UsageInfo,
};
use rover_ide::runconfig::nextest::TestRunner;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashMap;
use serde_json::Value;

use crate::config::ExternalLinterOptions;
use crate::convert;
use crate::handlers::console::{ConsoleLaunch, ConsoleLaunchError};
use crate::protocol::{
    self, Banner, CONFIGURE_CARGO_FEATURES_COMMAND, CargoAttachCandidate, CargoProfileInfo,
    CargoRunTargetParams, CargoWorkspaceResult, ConfigureCargoFeaturesArgs, ConsoleVariable,
    CreateCrateResult, DebugTarget, EditActionResult, ExpandMacro, ExpandMacroParams,
    ExpandedMacro, ExpressionType, ExpressionTypeInfo, ExpressionTypeParams, ExpressionTypeResult,
    ExternalDocs, ExternalDocsUrls, FeatureState, FindUsages, GotoSuper, GotoSuperResult,
    InstallCargoGenerateResult, JoinLines, JoinLinesParams, MacroExpansion, MoveDirection,
    MoveStatement, MoveStatementParams, NewParameterValue, NewProjectParams,
    NewProjectTemplatesResult, NewProjectValidateResult, NextestDebugTargets,
    NextestDebugTargetsParams, NextestRerunFailed, NextestRerunFailedParams,
    OPEN_EXTERNAL_DOC_COMMAND, ParentModule, PasteKind, PasteMode, PasteTransform,
    PasteTransformParams, PasteTransformResult, RefactoringKind, RefactoringPrepareData,
    RefactoringUserInput, RoverExpandMacro, RoverExpandMacroParams, Runnable, Runnables,
    RunnablesParams, ShareInPlayground, ShareInPlaygroundParams, ShareInPlaygroundResult,
    SmartEnter, SmartEnterParams, SmartEnterResult, SsrTemplate, SurroundWithApply,
    SurroundWithApplyParams, SurroundWithList, SurroundWithListParams, SurroundWithListResult,
    Surrounder, TOGGLE_CARGO_FEATURE_COMMAND, ToggleCargoFeatureArgs, UsageItem,
};
use crate::sandbox::Sandbox;
use crate::server::{ClientConfig, Notifier, RequestDispatcher};
use crate::state::{SharedState, SuggestedRefactoring};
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
    pub dispatch: CallDispatchKind,
}

/// How the calls of a [`CallHierarchyCall`] reach the function, sent to the client as the
/// `dispatch` of the `data` of the call hierarchy item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CallDispatchKind {
    /// The calls resolve to the function itself.
    #[default]
    Direct,
    /// The calls go through a trait method, on a generic parameter or a trait object.
    Trait,
    /// The calls resolve to an implementation of the trait method.
    Implementation,
}

impl CallDispatchKind {
    fn data(self) -> Option<Value> {
        let dispatch = match self {
            CallDispatchKind::Direct => return None,
            CallDispatchKind::Trait => "trait",
            CallDispatchKind::Implementation => "implementation",
        };
        Some(serde_json::json!({ "dispatch": dispatch }))
    }
}

/// An edit computed by an editing action together with the selection after it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceChange {
    pub edit: WorkspaceEdit,
    /// A range in the edited text of its file.
    pub selection: Option<FileRange>,
}

/// A run of an interactive refactoring, replaying the answers the user gave so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefactoringRun<'a> {
    pub kind: RefactoringKind,
    pub selection: FileRange,
    /// The files of `moveFiles`.
    pub files: &'a [FileId],
    /// The answers to the steps of the refactoring, in order.
    pub answers: &'a [RefactoringUserInput],
    /// Applies the refactoring despite conflicts instead of reporting them.
    pub ignore_conflicts: bool,
}

/// How far a [`RefactoringRun`] got.
#[derive(Debug, Clone, PartialEq)]
pub enum RefactoringRunOutcome {
    /// The refactoring is not available for the selection.
    NotApplicable(String),
    /// The refactoring asks the user for the next step.
    NeedsInput(RefactoringPrepareData),
    /// The refactoring would cause these problems.
    Conflicts(Vec<String>),
    /// The refactoring refused the input of the user.
    Failed(String),
    Done(RefactoringChange),
}

/// The changes of a completed refactoring.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefactoringChange {
    pub edit: WorkspaceEdit,
    /// Where the selection ends up, in the edited text.
    pub selection: Option<FileRange>,
    /// The ranges the user edits together afterwards, in the edited text.
    pub linked_ranges: Vec<FileRange>,
}

/// The type of an expression, `rover/expressionType`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionTypeEntry {
    pub range: TextRange,
    pub ty: String,
    pub coerced_ty: Option<String>,
    pub deref_ty: Option<String>,
}

/// The code `rover/shareInPlayground` shares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaygroundCode {
    pub text: String,
    pub has_selection: bool,
    pub channel: String,
    pub edition: String,
}

/// A code lens of a Cargo manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoLens {
    pub range: TextRange,
    pub manifest_path: String,
    pub package_id: String,
    pub kind: CargoLensKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CargoLensKind {
    /// A feature, toggled by clicking it in workspace packages.
    Feature {
        name: String,
        enabled: bool,
        toggleable: bool,
    },
    /// The `[features]` table of a workspace package.
    ConfigureFeatures,
    /// The documentation of a dependency.
    Docs { url: String },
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

    /// The problems of the parts of a file around `edited`, the ranges edited since the
    /// problems of the whole file were computed, with the ranges of these parts, which hold
    /// the problems of the edits. `None` if the parts are not checked apart from the file.
    fn edited_diagnostics(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        edited: &[TextRange],
    ) -> Option<(Vec<TextRange>, Vec<Annotation>)> {
        None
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

    /// The occurrences of the local binding at `position`, renamed together as it is edited.
    fn linked_editing_ranges(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<TextRange> {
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

    /// A `workspace/executeCommand` other than the commands of the server.
    fn execute_command(
        &self,
        db: &Arc<RoverDb>,
        command: &str,
        arguments: &[Value],
    ) -> anyhow::Result<Option<Value>> {
        Err(LspError {
            code: error_code::INVALID_PARAMS,
            message: format!("unknown command `{command}`"),
        }
        .into())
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

    /// Runnables of a file, or only those at `offset`; tests run with `test_runner`, or the
    /// configured runner, and build with the Cargo `profile`, or the configured one.
    fn runnables(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        offset: Option<TextSize>,
        test_runner: Option<TestRunner>,
        profile: Option<&str>,
    ) -> Vec<Runnable> {
        Vec::new()
    }

    /// The Cargo profiles of the workspace of the Cargo project with the given manifest.
    fn cargo_profiles(&self, db: &DbSnapshot<'_>, manifest_path: &str) -> Vec<CargoProfileInfo> {
        Vec::new()
    }

    /// The runnable re-running only the failed tests of a run with `cargo nextest`.
    fn nextest_rerun_failed(&self, params: &NextestRerunFailedParams) -> Option<Runnable> {
        None
    }

    /// Builds the test binaries of a runnable with `cargo nextest list`, on a thread of its
    /// own, and returns the processes running its tests under a debugger.
    fn nextest_debug_targets(
        &self,
        db: &Arc<RoverDb>,
        params: &NextestDebugTargetsParams,
    ) -> Result<Vec<DebugTarget>, String> {
        Err("Debugging tests is not supported".to_owned())
    }

    /// Runs the external linter on the Cargo project of `file_id`, or on all of them, on a
    /// thread of its own; returns its diagnostics by document, `None` if it was cancelled
    /// through `cancel` or failed.
    fn flycheck(
        &self,
        db: &Arc<RoverDb>,
        file_id: Option<FileId>,
        options: &ExternalLinterOptions,
        cancel: &CancellationToken,
    ) -> Option<FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>> {
        Some(FxHashMap::default())
    }

    /// The external linter settings changed.
    fn configure_linter(&self, db: &Arc<RoverDb>, options: &ExternalLinterOptions) {}

    /// A document was opened; the place to load the project of a file outside the loaded
    /// ones.
    fn did_open(&self, db: &Arc<RoverDb>, file_id: FileId) {}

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

    /// Runs an interactive refactoring in the sandbox up to the first step the user did not
    /// answer yet.
    fn run_refactoring(
        &self,
        sandbox: &Sandbox,
        run: &RefactoringRun<'_>,
    ) -> RefactoringRunOutcome {
        RefactoringRunOutcome::NotApplicable("The refactoring is not available here".to_owned())
    }

    /// A refactoring to suggest for the last edit of `file_id`, whose text was `old_text`.
    fn suggested_refactoring(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        old_text: &str,
    ) -> Option<SuggestedRefactoring> {
        None
    }

    fn apply_suggested_refactoring(
        &self,
        sandbox: &Sandbox,
        refactoring: &SuggestedRefactoring,
        new_parameter_values: &[NewParameterValue],
    ) -> Result<WorkspaceEdit, String> {
        Err("The refactoring is not available anymore".to_owned())
    }

    /// The types of the expressions at `offset`, the innermost first, or of the expression
    /// exactly covering `selection`.
    fn expression_types(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        selection: Option<TextRange>,
    ) -> Vec<ExpressionTypeEntry> {
        Vec::new()
    }

    /// Completes the statement at `position`; the selection of the change is the caret.
    fn smart_enter(&self, sandbox: &Sandbox, position: FilePosition) -> Option<SourceChange> {
        None
    }

    /// Transforms text pasted over `range`: JSON into Rust structs, or adds the imports of the
    /// pasted code.
    fn paste_transform(
        &self,
        sandbox: &Sandbox,
        range: FileRange,
        pasted_text: &str,
        mode: PasteMode,
    ) -> Option<(SourceChange, PasteKind)> {
        None
    }

    /// The code to share: the selection, or the whole file if it is empty.
    fn playground_code(&self, db: &DbSnapshot<'_>, selection: FileRange) -> Option<PlaygroundCode> {
        None
    }

    /// Uploads the code of `selection` to the playground, returning its URL.
    fn share_in_playground(
        &self,
        db: &Arc<RoverDb>,
        selection: FileRange,
    ) -> Result<String, String> {
        Err("Sharing code is not supported".to_owned())
    }

    /// The declaration of the module `name`, a new file of `directory`, in the module owning
    /// the directory.
    fn attach_module(
        &self,
        sandbox: &Sandbox,
        directory: &VfsPath,
        name: &str,
    ) -> Result<WorkspaceEdit, String> {
        Err("Cannot find the module owning the directory".to_owned())
    }

    /// Creates a Cargo package in `parent` with `cargo init` and attaches it.
    fn create_crate(
        &self,
        db: &Arc<RoverDb>,
        parent: &VfsPath,
        name: &str,
        binary: bool,
    ) -> CreateCrateResult {
        CreateCrateResult {
            valid: false,
            error: Some("Creating crates is not supported".to_owned()),
            created_manifest_uri: None,
        }
    }

    fn new_project_templates(&self, db: &Arc<RoverDb>) -> NewProjectTemplatesResult {
        creation::default_templates(None, false)
    }

    fn validate_new_project(&self, params: &NewProjectParams) -> NewProjectValidateResult {
        creation::validate_project(params, false)
    }

    /// Creates a project as `params` describe, returning its directory.
    fn create_new_project(&self, params: &NewProjectParams) -> Result<String, String> {
        Err("Creating projects is not supported".to_owned())
    }

    fn install_cargo_generate(&self, toolchain_path: Option<&str>) -> InstallCargoGenerateResult {
        InstallCargoGenerateResult {
            success: false,
            stderr: Some("No Rust toolchain".to_owned()),
        }
    }

    /// The banners of the workspace and of the open files.
    fn banners(&self, db: &DbSnapshot<'_>, open_files: &[FileId]) -> Vec<Banner> {
        Vec::new()
    }

    /// The feature toggles and documentation links of a Cargo manifest.
    fn cargo_lenses(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<CargoLens> {
        Vec::new()
    }

    fn attach_cargo_project(&self, db: &Arc<RoverDb>, manifest_path: &str) -> Result<(), String> {
        Err("Cargo projects are not supported".to_owned())
    }

    fn detach_cargo_project(&self, db: &Arc<RoverDb>, manifest_path: &str) -> bool {
        false
    }

    /// Sets the state of `features` of a package, all of its features if empty.
    fn modify_features(
        &self,
        db: &Arc<RoverDb>,
        manifest_path: &str,
        package_id: &str,
        features: &[String],
        state: FeatureState,
    ) -> bool {
        false
    }

    /// Forgets the features the user enabled or disabled in a package, in all packages of the
    /// project if `package_id` is `None`.
    fn reset_features(
        &self,
        db: &Arc<RoverDb>,
        manifest_path: &str,
        package_id: Option<&str>,
    ) -> bool {
        false
    }

    /// The manifests the Attach Cargo Project picker suggests.
    fn cargo_attach_candidates(&self, db: &Arc<RoverDb>) -> Vec<CargoAttachCandidate> {
        Vec::new()
    }

    /// Toggles a feature of a workspace package, `rover.toggleCargoFeature`.
    fn toggle_cargo_feature(&self, db: &Arc<RoverDb>, args: &ToggleCargoFeatureArgs) -> bool {
        false
    }

    fn run_target(&self, db: &DbSnapshot<'_>, params: &CargoRunTargetParams) -> Option<Runnable> {
        None
    }

    fn configure_toolchain(
        &self,
        db: &Arc<RoverDb>,
        toolchain_path: Option<&str>,
        explicit_path_to_stdlib: Option<&str>,
    ) -> Result<(), String> {
        Err("Toolchains are not supported".to_owned())
    }

    /// How to start the console of the Cargo project of `manifest_path`, or of the first one.
    fn console_launch(
        &self,
        db: &Arc<RoverDb>,
        manifest_path: Option<&str>,
    ) -> Result<ConsoleLaunch, ConsoleLaunchError> {
        Err(ConsoleLaunchError::NoCargoProject)
    }

    fn console_opened(&self, db: &Arc<RoverDb>, session_id: &str) {}

    /// A command of the console finished; `command` is `None` for empty input.
    fn console_executed(
        &self,
        db: &Arc<RoverDb>,
        session_id: &str,
        command: Option<&str>,
        success: bool,
    ) {
    }

    fn console_closed(&self, session_id: &str) {}

    /// The declarations of the commands run in the console.
    fn console_variables(&self, db: &DbSnapshot<'_>, session_id: &str) -> Vec<ConsoleVariable> {
        Vec::new()
    }

    /// Completes `code` typed in the console at `offset`, in the context of its commands.
    fn console_complete(
        &self,
        sandbox: &Sandbox,
        session_id: &str,
        code: &str,
        offset: TextSize,
    ) -> Option<lsp::CompletionList> {
        None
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
    pub(crate) state: &'a SharedState,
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
    pub(crate) state: &'a SharedState,
}

impl ExclusiveContext<'_> {
    pub fn db(&self) -> &RoverDb {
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
    pub fn range_after_edit(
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
    pub(crate) state: &'a SharedState,
}

/// What a handler running on a thread of its own sees: it may block, on processes or on the
/// network, without holding a snapshot of the database.
pub struct SlowContext<'a> {
    pub db: &'a Arc<RoverDb>,
    pub hooks: &'a dyn EngineHooks,
    pub client: &'a ClientConfig,
    pub(crate) state: &'a SharedState,
}

impl SlowContext<'_> {
    /// Runs `f` with a snapshot of the database, released when it returns.
    pub fn read<T>(
        &self,
        f: impl FnOnce(&RequestContext<'_, '_>) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let snapshot = self.db.snapshot();
        let cx = RequestContext {
            db: &snapshot,
            hooks: self.hooks,
            client: self.client,
            state: self.state,
        };
        snapshot.run(|_| f(&cx)).map_err(|_| {
            anyhow!(LspError {
                code: error_code::CONTENT_MODIFIED,
                message: "the document changed".to_owned(),
            })
        })?
    }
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
        .on::<req::LinkedEditingRange>(linked_editing_range)
        .on::<req::SemanticTokensFullRequest>(semantic_tokens_full)
        .on::<req::SemanticTokensFullDeltaRequest>(semantic_tokens_full_delta)
        .on::<req::SemanticTokensRangeRequest>(semantic_tokens_range)
        .on::<req::InlayHintRequest>(inlay_hint)
        .on::<req::CallHierarchyPrepare>(call_hierarchy_prepare)
        .on::<req::CallHierarchyIncomingCalls>(incoming_calls)
        .on::<req::CallHierarchyOutgoingCalls>(outgoing_calls)
        .on_sync::<req::ExecuteCommand>(cargo::execute_command)
        .on::<ExpandMacro>(expand_macro)
        .on::<ParentModule>(parent_module)
        .on::<ExternalDocs>(external_docs)
        .on::<Runnables>(runnables)
        .on::<NextestRerunFailed>(nextest_rerun_failed)
        .on_slow::<NextestDebugTargets>(nextest_debug_targets)
        .on::<FindUsages>(find_usages)
        .on::<RoverExpandMacro>(rover_expand_macro)
        .on::<GotoSuper>(goto_super)
        .on::<ExpressionType>(expression_type)
        .on_exclusive_edit::<JoinLines>(join_lines)
        .on_exclusive_edit::<MoveStatement>(move_statement)
        .on_exclusive_edit::<SmartEnter>(smart_enter)
        .on::<SurroundWithList>(surround_with_list)
        .on_exclusive_edit::<SurroundWithApply>(surround_with_apply)
        .on_exclusive_edit::<PasteTransform>(paste_transform)
        .on_slow::<ShareInPlayground>(share_in_playground)
        .on_exclusive_edit::<protocol::CreateFile>(creation::create_file)
        .on_sync::<protocol::CreateCrate>(creation::create_crate)
        .on_sync::<protocol::NewProjectTemplates>(creation::templates)
        .on_slow::<protocol::NewProjectValidate>(creation::validate)
        .on_slow::<protocol::NewProjectCreate>(creation::create_project)
        .on_slow::<protocol::InstallCargoGenerate>(creation::install_cargo_generate)
        .on_exclusive::<protocol::RefactoringPrepare>(refactoring::prepare)
        .on_exclusive::<protocol::RefactoringValidate>(refactoring::validate)
        .on_exclusive_edit::<protocol::RefactoringApply>(refactoring::apply)
        .on_exclusive_edit::<protocol::SuggestedRefactoringApply>(refactoring::apply_suggested)
        .on::<protocol::CargoWorkspace>(cargo::workspace)
        .on_sync::<protocol::CargoRefresh>(cargo::refresh)
        .on_sync::<protocol::CargoAttach>(cargo::attach)
        .on_sync::<protocol::CargoDetach>(cargo::detach)
        .on_sync::<protocol::CargoModifyFeatures>(cargo::modify_features)
        .on_sync::<protocol::CargoResetFeatures>(cargo::reset_features)
        .on_sync::<protocol::CargoAttachCandidates>(cargo::attach_candidates)
        .on::<protocol::CargoRunTarget>(cargo::run_target)
        .on::<protocol::CargoProfiles>(cargo::profiles)
        .on_sync::<protocol::LinterStatusRequest>(cargo::linter_status)
        .on_sync::<protocol::LinterConfigure>(cargo::linter_configure)
        .on_sync::<protocol::ToolchainConfigure>(cargo::toolchain_configure)
        .on::<protocol::SsrPredefined>(ssr::predefined)
        .on::<protocol::SsrSearch>(ssr::search)
        .on_edit::<protocol::SsrReplace>(ssr::replace)
        .on_sync::<protocol::ConsoleStart>(console::start)
        .on_sync::<protocol::ConsoleEval>(console::eval)
        .on_sync::<protocol::ConsoleStop>(console::stop)
        .on_sync::<protocol::ConsoleRestart>(console::restart)
        .on::<protocol::ConsoleVariables>(console::variables)
        .on_exclusive::<protocol::ConsoleComplete>(console::complete)
        .finish();
}

/// The client command running a runnable, handled by the editor.
pub const RUN_SINGLE_COMMAND: &str = "rust-analyzer.runSingle";

pub(crate) type Handled<R> = anyhow::Result<<R as lsp::request::Request>::Result>;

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
    let mut context = params.context;
    let organizes_imports = context.only.as_ref().is_some_and(|only| {
        only.iter().any(|kind| {
            lsp::CodeActionKind::SOURCE_ORGANIZE_IMPORTS
                .as_str()
                .starts_with(kind.as_str())
        })
    });
    if organizes_imports {
        let unused_imports = cx.state.unused_imports.lock();
        let reported = unused_imports
            .iter()
            .filter(|(uri, _)| {
                cx.file_id(uri)
                    .is_ok_and(|file_id| file_id == range.file_id)
            })
            .flat_map(|(_, diagnostics)| diagnostics.iter().cloned());
        context.diagnostics.extend(reported);
    }
    let actions = cx.hooks.code_actions(cx.db, range, &context);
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
        .runnables(cx.db, file_id, None, None, None)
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
    lenses.extend(
        cx.hooks
            .cargo_lenses(cx.db, file_id)
            .iter()
            .map(|lens| cargo_lens(&line_index, lens)),
    );
    Ok(Some(lenses))
}

/// The code lens of a Cargo manifest: a feature toggle, the feature settings or a docs link.
fn cargo_lens(line_index: &LineIndex, lens: &CargoLens) -> lsp::CodeLens {
    let command = match &lens.kind {
        CargoLensKind::Feature {
            name,
            enabled,
            toggleable,
        } => {
            let title = format!("[{}] {name}", if *enabled { "✓" } else { " " });
            let arguments = toggleable.then(|| {
                vec![serde_json::json!(ToggleCargoFeatureArgs {
                    manifest_path: lens.manifest_path.clone(),
                    package_id: lens.package_id.clone(),
                    feature: name.clone(),
                })]
            });
            let command = if *toggleable {
                TOGGLE_CARGO_FEATURE_COMMAND
            } else {
                ""
            };
            lsp::Command::new(title, command.to_owned(), arguments)
        }
        CargoLensKind::ConfigureFeatures => lsp::Command::new(
            "Configure features".to_owned(),
            CONFIGURE_CARGO_FEATURES_COMMAND.to_owned(),
            Some(vec![serde_json::json!(ConfigureCargoFeaturesArgs {
                manifest_path: lens.manifest_path.clone(),
                package_id: lens.package_id.clone(),
            })]),
        ),
        CargoLensKind::Docs { url } => lsp::Command::new(
            "Docs".to_owned(),
            OPEN_EXTERNAL_DOC_COMMAND.to_owned(),
            Some(vec![Value::String(url.clone())]),
        ),
    };
    lsp::CodeLens {
        range: convert::range(line_index, lens.range),
        command: Some(command),
        data: None,
    }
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

/// The occurrences of the binding at the position, edited together.
fn linked_editing_range(
    cx: &RequestContext<'_, '_>,
    params: lsp::LinkedEditingRangeParams,
) -> Handled<req::LinkedEditingRange> {
    let position = cx.file_position(&params.text_document_position_params)?;
    let ranges = cx.hooks.linked_editing_ranges(cx.db, position);
    if !ranges
        .iter()
        .any(|range| range.contains_inclusive(position.offset))
        || ranges.len() < 2
    {
        return Ok(None);
    }
    let text = cx
        .db
        .file_text(position.file_id)
        .ok_or_else(|| anyhow!("file {:?} has no text", position.file_id))?;
    let names: Vec<&str> = ranges
        .iter()
        .filter_map(|range| text.get(std::ops::Range::<usize>::from(*range)))
        .collect();
    if names.len() != ranges.len() || names.windows(2).any(|pair| pair[0] != pair[1]) {
        return Ok(None);
    }
    let line_index = cx.line_index(position.file_id)?;
    Ok(Some(lsp::LinkedEditingRanges {
        ranges: ranges
            .iter()
            .map(|range| convert::range(&line_index, *range))
            .collect(),
        word_pattern: Some(r"[\p{L}_][\p{L}\p{N}_]*".to_owned()),
    }))
}

fn semantic_tokens_full(
    cx: &RequestContext<'_, '_>,
    params: lsp::SemanticTokensParams,
) -> Handled<req::SemanticTokensFullRequest> {
    let tokens = document_semantic_tokens(cx, &params.text_document.uri)?;
    Ok(Some(tokens.into()))
}

fn semantic_tokens_full_delta(
    cx: &RequestContext<'_, '_>,
    params: lsp::SemanticTokensDeltaParams,
) -> Handled<req::SemanticTokensFullDeltaRequest> {
    let uri = &params.text_document.uri;
    let previous = cx
        .state
        .semantic_tokens
        .lock()
        .get(uri)
        .filter(|tokens| tokens.result_id.as_ref() == Some(&params.previous_result_id))
        .map(|tokens| tokens.data.clone());
    let tokens = document_semantic_tokens(cx, uri)?;
    Ok(Some(match previous {
        Some(previous) => {
            lsp::SemanticTokensFullDeltaResult::TokensDelta(lsp::SemanticTokensDelta {
                edits: convert::semantic_token_edits(&previous, &tokens.data),
                result_id: tokens.result_id,
            })
        }
        None => lsp::SemanticTokensFullDeltaResult::Tokens(tokens),
    }))
}

/// The semantic tokens of the whole document `uri`, remembered for the delta requests that
/// follow.
fn document_semantic_tokens(
    cx: &RequestContext<'_, '_>,
    uri: &lsp::Url,
) -> anyhow::Result<lsp::SemanticTokens> {
    let file_id = cx.file_id(uri)?;
    let line_index = cx.line_index(file_id)?;
    let highlights = cx.hooks.highlighting(cx.db, file_id, None);
    let mut tokens = convert::semantic_tokens(&line_index, highlights);
    tokens.result_id = Some(cx.state.next_id());
    cx.state
        .semantic_tokens
        .lock()
        .insert(uri.clone(), tokens.clone());
    Ok(tokens)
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
            let mut from = convert::call_hierarchy_item(cx.db, &call.target)?;
            from.data = call.dispatch.data();
            Ok(lsp::CallHierarchyIncomingCall {
                from,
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
            let mut to = convert::call_hierarchy_item(cx.db, &call.target)?;
            to.data = call.dispatch.data();
            Ok(lsp::CallHierarchyOutgoingCall {
                to,
                from_ranges: call_ranges(cx, position.file_id, &call.ranges)?,
            })
        })
        .collect::<anyhow::Result<_>>()
        .map(Some)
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
    Ok(cx.hooks.runnables(
        cx.db,
        file_id,
        offset,
        params.test_runner,
        params.profile.as_deref(),
    ))
}

fn nextest_rerun_failed(
    cx: &RequestContext<'_, '_>,
    params: NextestRerunFailedParams,
) -> Handled<NextestRerunFailed> {
    Ok(cx.hooks.nextest_rerun_failed(&params))
}

fn nextest_debug_targets(
    cx: &SlowContext<'_>,
    params: NextestDebugTargetsParams,
) -> Handled<NextestDebugTargets> {
    cx.hooks
        .nextest_debug_targets(cx.db, &params)
        .map_err(|error| LspError::request_failed(error).into())
}

fn find_usages(cx: &RequestContext<'_, '_>, params: lsp::ReferenceParams) -> Handled<FindUsages> {
    let position = cx.file_position(&params.text_document_position)?;
    cx.hooks
        .find_usages(cx.db, position, params.context.include_declaration)
        .iter()
        .map(|usage| {
            let location = convert::location(
                cx.db,
                FileRange {
                    file_id: usage.file_id,
                    range: usage.range,
                },
            )?;
            Ok(UsageItem {
                location,
                usage_type: usage.usage_type.map(|it| it.name().to_owned()),
                is_test: usage.is_test_usage,
                is_write: usage.access.is_some_and(|it| it.is_write()),
            })
        })
        .collect::<anyhow::Result<_>>()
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

fn expression_type(
    cx: &RequestContext<'_, '_>,
    params: ExpressionTypeParams,
) -> Handled<ExpressionType> {
    let position = cx.file_position(&lsp::TextDocumentPositionParams::new(
        params.text_document.clone(),
        params.position,
    ))?;
    let selection = params
        .selection
        .map(|range| cx.file_range(&params.text_document, range))
        .transpose()?
        .map(|range| range.range)
        .filter(|range| !range.is_empty());
    let text = cx
        .db
        .file_text(position.file_id)
        .ok_or_else(|| anyhow!("file {:?} has no text", position.file_id))?;
    let line_index = cx.line_index(position.file_id)?;
    let expressions = cx
        .hooks
        .expression_types(cx.db, position, selection)
        .into_iter()
        .map(|entry| ExpressionTypeInfo {
            range: convert::range(&line_index, entry.range),
            text: text
                .get(std::ops::Range::<usize>::from(entry.range))
                .unwrap_or_default()
                .to_owned(),
            ty: entry.ty,
            coerced_ty: entry.coerced_ty,
            deref_ty: entry.deref_ty,
        })
        .collect();
    Ok(ExpressionTypeResult { expressions })
}

fn smart_enter(
    cx: &ExclusiveContext<'_>,
    params: SmartEnterParams,
) -> anyhow::Result<Edited<SmartEnterResult>> {
    let position = cx.file_position(&lsp::TextDocumentPositionParams::new(
        params.text_document,
        params.position,
    ))?;
    let Some(change) = cx.hooks.smart_enter(cx.sandbox, position) else {
        return Ok(Edited::Immediate(SmartEnterResult::default()));
    };
    let caret = change
        .selection
        .map(|selection| cx.range_after_edit(&change.edit, selection))
        .transpose()?
        .map(|range| range.end);
    if change.edit.is_empty() {
        return Ok(Edited::Immediate(SmartEnterResult {
            applied: false,
            position: caret,
        }));
    }
    Ok(Edited::ApplyEdit {
        edit: convert::workspace_edit(cx.db(), &change.edit)?,
        label: Some("Complete current statement".to_owned()),
        applied: SmartEnterResult {
            applied: true,
            position: caret,
        },
        rejected: SmartEnterResult::default(),
    })
}

fn paste_transform(
    cx: &ExclusiveContext<'_>,
    params: PasteTransformParams,
) -> anyhow::Result<Edited<PasteTransformResult>> {
    let range = cx.file_range(&params.text_document, params.range)?;
    let Some((change, kind)) =
        cx.hooks
            .paste_transform(cx.sandbox, range, &params.pasted_text, params.mode)
    else {
        return Ok(Edited::Immediate(PasteTransformResult::default()));
    };
    if change.edit.is_empty() {
        return Ok(Edited::Immediate(PasteTransformResult::default()));
    }
    Ok(Edited::ApplyEdit {
        edit: convert::workspace_edit(cx.db(), &change.edit)?,
        label: Some("Paste".to_owned()),
        applied: PasteTransformResult {
            applied: true,
            kind: Some(kind),
        },
        rejected: PasteTransformResult::default(),
    })
}

fn share_in_playground(
    cx: &SlowContext<'_>,
    params: ShareInPlaygroundParams,
) -> Handled<ShareInPlayground> {
    let (selection, code) = cx.read(|cx| {
        let file_id = cx.file_id(&params.text_document.uri)?;
        let selection = match params.selection {
            Some(range) => cx.file_range(&params.text_document, range)?,
            None => FileRange {
                file_id,
                range: TextRange::empty(TextSize::new(0)),
            },
        };
        Ok((selection, cx.hooks.playground_code(cx.db, selection)))
    })?;
    let code = code.ok_or_else(|| LspError::request_failed("Nothing to share here"))?;
    if !params.execute {
        return Ok(ShareInPlaygroundResult::Preview {
            code_preview: code.text,
            has_selection: code.has_selection,
            channel: code.channel,
            edition: code.edition,
        });
    }
    let url = cx
        .hooks
        .share_in_playground(cx.db, selection)
        .map_err(LspError::request_failed)?;
    Ok(ShareInPlaygroundResult::Shared { url })
}
