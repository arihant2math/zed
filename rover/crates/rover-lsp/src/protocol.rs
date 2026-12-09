//! LSP extensions spoken by `rover-lsp`: the `rust-analyzer/*` and `experimental/*` methods Zed
//! already supports for Rust, and the custom `rover/*` methods.

use camino::Utf8PathBuf;
use indexmap::IndexMap;
use lsp_types::notification::Notification;
use lsp_types::request::Request;
use lsp_types::{
    Location, LocationLink, Position, Range, TextDocumentIdentifier, TextDocumentPositionParams,
    Url,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

// Extensions shared with rust-analyzer

pub enum ExpandMacro {}

impl Request for ExpandMacro {
    type Params = ExpandMacroParams;
    type Result = Option<ExpandedMacro>;
    const METHOD: &'static str = "rust-analyzer/expandMacro";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandMacroParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
}

/// The recursive, formatted expansion of the macro call at a position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandedMacro {
    pub name: String,
    pub expansion: String,
}

pub enum ParentModule {}

impl Request for ParentModule {
    type Params = TextDocumentPositionParams;
    type Result = Option<Vec<LocationLink>>;
    const METHOD: &'static str = "experimental/parentModule";
}

pub enum ExternalDocs {}

impl Request for ExternalDocs {
    type Params = TextDocumentPositionParams;
    type Result = Option<ExternalDocsUrls>;
    const METHOD: &'static str = "experimental/externalDocs";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalDocsUrls {
    pub web: Option<String>,
    pub local: Option<String>,
}

pub enum Runnables {}

impl Request for Runnables {
    type Params = RunnablesParams;
    type Result = Vec<Runnable>;
    const METHOD: &'static str = "experimental/runnables";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnablesParams {
    pub text_document: TextDocumentIdentifier,
    #[serde(default)]
    pub position: Option<Position>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Runnable {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationLink>,
    #[serde(flatten)]
    pub args: RunnableArgs,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "args", rename_all = "lowercase")]
pub enum RunnableArgs {
    Cargo(CargoRunnableArgs),
    Shell(ShellRunnableArgs),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRunnableArgs {
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub environment: IndexMap<String, String>,
    pub cwd: Utf8PathBuf,
    /// A command run instead of `cargo`.
    #[serde(default)]
    pub override_cargo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<Utf8PathBuf>,
    /// The cargo command with its options, e.g. `test --package foo --lib`.
    #[serde(default)]
    pub cargo_args: Vec<String>,
    /// The arguments passed after `--`.
    #[serde(default)]
    pub executable_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellRunnableArgs {
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub environment: IndexMap<String, String>,
    pub cwd: Utf8PathBuf,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
}

pub enum RunFlycheck {}

impl Notification for RunFlycheck {
    type Params = RunFlycheckParams;
    const METHOD: &'static str = "rust-analyzer/runFlycheck";
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunFlycheckParams {
    #[serde(default)]
    pub text_document: Option<TextDocumentIdentifier>,
}

pub enum CancelFlycheck {}

impl Notification for CancelFlycheck {
    type Params = ();
    const METHOD: &'static str = "rust-analyzer/cancelFlycheck";
}

pub enum ClearFlycheck {}

impl Notification for ClearFlycheck {
    type Params = ();
    const METHOD: &'static str = "rust-analyzer/clearFlycheck";
}

/// The progress token of external linter runs, which Zed treats as disk-based diagnostics.
pub const FLYCHECK_PROGRESS_TOKEN: &str = "rust-analyzer/flycheck";

pub enum ServerStatusNotification {}

impl Notification for ServerStatusNotification {
    type Params = ServerStatusParams;
    const METHOD: &'static str = "experimental/serverStatus";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatusParams {
    pub health: Health,
    /// Whether the server has finished loading the project and has no pending work.
    pub quiescent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Health {
    Ok,
    Warning,
    Error,
}

// Macro expansion

pub enum RoverExpandMacro {}

impl Request for RoverExpandMacro {
    type Params = RoverExpandMacroParams;
    type Result = Option<MacroExpansion>;
    const METHOD: &'static str = "rover/expandMacro";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoverExpandMacroParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
    /// Expands all nested macro calls instead of a single step.
    pub recursive: bool,
    /// The number of single expansion steps, starting from 1.
    #[serde(default)]
    pub step: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroExpansion {
    pub title: String,
    pub macro_name: String,
    pub macro_kind: MacroKind,
    pub expansion: String,
    pub can_expand_further: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MacroKind {
    MacroCall,
    Derive,
    Attribute,
}

// Navigation and editing actions

pub enum GotoSuper {}

impl Request for GotoSuper {
    type Params = TextDocumentPositionParams;
    type Result = GotoSuperResult;
    const METHOD: &'static str = "rover/gotoSuper";
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GotoSuperResult {
    pub locations: Vec<LocationLink>,
}

/// The result of an action that edits the document through `workspace/applyEdit`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditActionResult {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Range>,
}

pub enum JoinLines {}

impl Request for JoinLines {
    type Params = JoinLinesParams;
    type Result = EditActionResult;
    const METHOD: &'static str = "rover/joinLines";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinLinesParams {
    pub text_document: TextDocumentIdentifier,
    pub ranges: Vec<Range>,
}

pub enum MoveStatement {}

impl Request for MoveStatement {
    type Params = MoveStatementParams;
    type Result = EditActionResult;
    const METHOD: &'static str = "rover/moveStatement";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveStatementParams {
    pub text_document: TextDocumentIdentifier,
    pub selection: Range,
    pub direction: MoveDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveDirection {
    Up,
    Down,
    Left,
    Right,
}

pub enum SurroundWithList {}

impl Request for SurroundWithList {
    type Params = SurroundWithListParams;
    type Result = SurroundWithListResult;
    const METHOD: &'static str = "rover/surroundWith/list";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurroundWithListParams {
    pub text_document: TextDocumentIdentifier,
    pub selection: Range,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurroundWithListResult {
    pub items: Vec<Surrounder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Surrounder {
    pub id: String,
    pub label: String,
    pub category: SurrounderCategory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurrounderCategory {
    Expression,
    Statement,
}

pub enum SurroundWithApply {}

impl Request for SurroundWithApply {
    type Params = SurroundWithApplyParams;
    type Result = EditActionResult;
    const METHOD: &'static str = "rover/surroundWith/apply";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurroundWithApplyParams {
    pub text_document: TextDocumentIdentifier,
    pub selection: Range,
    pub surrounder_id: String,
}

// Interactive refactorings

pub enum RefactoringPrepare {}

impl Request for RefactoringPrepare {
    type Params = RefactoringPrepareParams;
    type Result = RefactoringPrepareResult;
    const METHOD: &'static str = "rover/refactoring/prepare";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefactoringKind {
    ChangeSignature,
    ExtractFunction,
    Inline,
    MoveItems,
    MoveFiles,
    ExtractTrait,
    ExtractStructFields,
    GenerateConstructor,
    GenerateGetter,
    GenerateSetter,
    ImplementMembers,
    IntroduceVariable,
    IntroduceConstant,
    IntroduceParameter,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringPrepareParams {
    pub kind: RefactoringKind,
    pub text_document: TextDocumentIdentifier,
    pub selection: Range,
    #[serde(default)]
    pub file_uris: Vec<Url>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RefactoringPrepareResult {
    #[serde(rename_all = "camelCase")]
    Prepared {
        session_id: String,
        data: RefactoringPrepareData,
    },
    NotApplicable {
        error: String,
    },
}

/// What the client shows to collect the input of a refactoring.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RefactoringPrepareData {
    #[serde(rename_all = "camelCase")]
    ChangeSignature {
        name: String,
        visibility: String,
        allows_visibility_change: bool,
        visibility_hints: Vec<String>,
        return_type: String,
        is_async: bool,
        is_unsafe: bool,
        parameters: Vec<SignatureParameter>,
        signature_preview: String,
    },
    #[serde(rename_all = "camelCase")]
    ExtractFunction {
        suggested_name: String,
        visibility: ExtractedVisibility,
        parameters: Vec<ExtractedParameter>,
        signature_preview: String,
    },
    #[serde(rename_all = "camelCase")]
    Inline {
        symbol_kind: InlineSymbolKind,
        name: String,
        occurrences_count: u32,
        is_writable: bool,
        invoked_on_reference: bool,
        allow_inline_this_only: bool,
        allow_keep_declaration: bool,
    },
    #[serde(rename_all = "camelCase")]
    MoveItems {
        source_file_path: String,
        suggested_target_path: String,
        nodes: Vec<MoveItemNode>,
    },
    #[serde(rename_all = "camelCase")]
    MoveFiles {
        files: Vec<MovedFile>,
        initial_target_dir: String,
        has_owning_module: bool,
    },
    #[serde(rename_all = "camelCase")]
    ExtractTrait {
        suggested_name: String,
        members: Vec<ExtractTraitMember>,
    },
    #[serde(rename_all = "camelCase")]
    ExtractStructFields { suggested_name: String },
    #[serde(rename_all = "camelCase")]
    MemberChooser {
        title: String,
        parent_name: String,
        parent_icon_kind: String,
        allow_empty_selection: bool,
        members: Vec<ChooserMember>,
    },
    #[serde(rename_all = "camelCase")]
    ExpressionChooser {
        step: ExpressionChooserStep,
        title: String,
        candidates: Vec<ExpressionCandidate>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureParameter {
    /// The index of the parameter in the original signature, `None` for new parameters.
    pub old_index: Option<u32>,
    pub pattern: String,
    pub ty: String,
    pub default_value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExtractedVisibility {
    Private,
    Public,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedParameter {
    pub id: String,
    pub name: String,
    pub ty: String,
    pub selected: bool,
    pub is_mutable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InlineSymbolKind {
    Function,
    Method,
    TypeAlias,
    Variable,
    Constant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItemNode {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub icon_kind: String,
    pub is_helper_group: bool,
    pub selected: bool,
    #[serde(default)]
    pub children: Vec<MoveItemNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedFile {
    pub uri: Url,
    pub name: String,
    pub is_directory: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractTraitMember {
    pub id: String,
    pub label: String,
    pub icon_kind: String,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChooserMember {
    pub id: String,
    pub label: String,
    pub icon_kind: String,
    pub selected_by_default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExpressionChooserStep {
    TargetExpression,
    Occurrences,
    Scope,
    EnclosingFunction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionCandidate {
    pub id: String,
    pub label: String,
    pub highlight_range: Range,
}

/// The values the user entered for a prepared refactoring, keyed by the field names of its
/// [`RefactoringPrepareData`]; the session validates them against the kind it was prepared for.
pub type RefactoringUserInput = Map<String, Value>;

pub enum RefactoringValidate {}

impl Request for RefactoringValidate {
    type Params = RefactoringValidateParams;
    type Result = RefactoringValidateResult;
    const METHOD: &'static str = "rover/refactoring/validate";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringValidateParams {
    pub session_id: String,
    pub input: RefactoringUserInput,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringValidateResult {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

pub enum RefactoringApply {}

impl Request for RefactoringApply {
    type Params = RefactoringApplyParams;
    type Result = RefactoringApplyResult;
    const METHOD: &'static str = "rover/refactoring/apply";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringApplyParams {
    pub session_id: String,
    pub input: RefactoringUserInput,
    #[serde(default)]
    pub force_ignore_conflicts: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringApplyResult {
    pub status: RefactoringStatus,
    pub next_step: Option<RefactoringPrepareData>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    pub next_selection: Option<Location>,
    #[serde(default)]
    pub linked_edit_ranges: Vec<Range>,
    pub error: Option<String>,
}

impl RefactoringApplyResult {
    pub fn error(message: impl Into<String>) -> RefactoringApplyResult {
        RefactoringApplyResult {
            status: RefactoringStatus::Error,
            next_step: None,
            conflicts: Vec::new(),
            next_selection: None,
            linked_edit_ranges: Vec::new(),
            error: Some(message.into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefactoringStatus {
    Applied,
    NeedsStep,
    Conflicts,
    Error,
}

// Cargo

pub enum CargoWorkspace {}

impl Request for CargoWorkspace {
    type Params = CargoWorkspaceParams;
    type Result = CargoWorkspaceResult;
    const METHOD: &'static str = "rover/cargo/workspace";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CargoWorkspaceParams {}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoWorkspaceResult {
    pub projects: Vec<CargoProjectInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProjectInfo {
    pub manifest_path: String,
    pub presentable_name: String,
    pub status: CargoProjectStatus,
    pub root_package: Option<CargoPackageInfo>,
    pub workspace_members: Vec<CargoPackageInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProjectStatus {
    pub kind: CargoProjectStatusKind,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CargoProjectStatusKind {
    UpToDate,
    NeedsUpdate,
    UpdateFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoPackageInfo {
    pub id: String,
    pub name: String,
    pub manifest_path: String,
    pub targets: Vec<CargoTargetInfo>,
    pub features: Vec<CargoFeatureInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoTargetInfo {
    pub name: String,
    pub kind: CargoTargetKind,
    pub crate_root: String,
    pub launch_command: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CargoTargetKind {
    Bin,
    Lib,
    Test,
    Bench,
    ExampleBin,
    ExampleLib,
    CustomBuild,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoFeatureInfo {
    pub name: String,
    pub state: FeatureState,
    pub deps: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureState {
    Enabled,
    Disabled,
}

pub enum CargoRefresh {}

impl Request for CargoRefresh {
    type Params = CargoRefreshParams;
    type Result = CargoRefreshResult;
    const METHOD: &'static str = "rover/cargo/refresh";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRefreshParams {
    #[serde(default)]
    pub manifest_path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRefreshResult {
    pub started: bool,
}

// Structural search and replace

pub enum SsrPredefined {}

impl Request for SsrPredefined {
    type Params = SsrPredefinedParams;
    type Result = SsrPredefinedResult;
    const METHOD: &'static str = "rover/ssr/predefined";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SsrPredefinedParams {}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrPredefinedResult {
    pub templates: Vec<SsrTemplate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrTemplate {
    pub id: String,
    pub name: String,
    pub search_pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace_pattern: Option<String>,
}

pub enum SsrSearch {}

impl Request for SsrSearch {
    type Params = SsrSearchParams;
    type Result = SsrSearchResult;
    const METHOD: &'static str = "rover/ssr/search";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SsrScope {
    Workspace,
    CurrentFile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrSearchParams {
    pub search_pattern: String,
    pub scope: SsrScope,
    #[serde(default)]
    pub text_document: Option<TextDocumentIdentifier>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrSearchResult {
    pub matches: Vec<SsrMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrMatch {
    pub id: String,
    pub uri: Url,
    pub range: Range,
    pub preview_line: String,
    pub line_number: u32,
}

pub enum SsrReplace {}

impl Request for SsrReplace {
    type Params = SsrReplaceParams;
    type Result = SsrReplaceResult;
    const METHOD: &'static str = "rover/ssr/replace";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrReplaceParams {
    pub search_pattern: String,
    pub replace_pattern: String,
    pub match_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrReplaceResult {
    pub replaced_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}
