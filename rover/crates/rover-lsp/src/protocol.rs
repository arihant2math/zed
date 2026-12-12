//! LSP extensions spoken by `rover-lsp`: the `rust-analyzer/*` and `experimental/*` methods Zed
//! already supports for Rust, and the custom `rover/*` methods.

use camino::Utf8PathBuf;
use indexmap::IndexMap;
use lsp_types::notification::Notification;
use lsp_types::request::Request;
use lsp_types::{
    CompletionList, LocationLink, Position, Range, TextDocumentIdentifier,
    TextDocumentPositionParams, Url,
};
use serde::{Deserialize, Serialize};

use rover_ide::runconfig::nextest::TestRunner;

use crate::config::LinterTool;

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
    /// Runs tests with this runner instead of the configured one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_runner: Option<TestRunner>,
    /// The Cargo profile to build with, overriding `runnables.profile` of the initialization
    /// options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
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

/// The `data` of the diagnostics of `unused_imports` warnings of the external linter: every
/// import the warning reports, which may be several for a single warning, e.g.
/// ``unused imports: `Read` and `Write` ``.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnusedImportsData {
    pub unused_imports: Vec<UnusedImportSpan>,
}

/// An unused import: its byte range in the file and the text of the range when the linter
/// ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnusedImportSpan {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

impl UnusedImportsData {
    /// The unused imports `diagnostic` reports, if it is an `unused_imports` warning.
    pub fn from_diagnostic(diagnostic: &lsp_types::Diagnostic) -> Option<UnusedImportsData> {
        serde_json::from_value(diagnostic.data.clone()?).ok()
    }
}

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

pub enum ExpressionType {}

impl Request for ExpressionType {
    type Params = ExpressionTypeParams;
    type Result = ExpressionTypeResult;
    const METHOD: &'static str = "rover/expressionType";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionTypeParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
    #[serde(default)]
    pub selection: Option<Range>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionTypeResult {
    /// The expressions around the position, the innermost first, or the selected one.
    pub expressions: Vec<ExpressionTypeInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionTypeInfo {
    pub range: Range,
    pub text: String,
    pub ty: String,
    /// The type after the coercions applied at the expression, if it differs.
    pub coerced_ty: Option<String>,
    /// The type after auto-dereferencing, if it differs.
    pub deref_ty: Option<String>,
}

pub enum SmartEnter {}

impl Request for SmartEnter {
    type Params = SmartEnterParams;
    type Result = SmartEnterResult;
    const METHOD: &'static str = "rover/smartEnter";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartEnterParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartEnterResult {
    pub applied: bool,
    /// The caret once the edit is applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
}

pub enum PasteTransform {}

impl Request for PasteTransform {
    type Params = PasteTransformParams;
    type Result = PasteTransformResult;
    const METHOD: &'static str = "rover/pasteTransform";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteTransformParams {
    pub text_document: TextDocumentIdentifier,
    /// The range the text is pasted over.
    pub range: Range,
    pub pasted_text: String,
    pub mode: PasteMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteMode {
    Auto,
    JsonToStruct,
    AutoImport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteKind {
    JsonToStruct,
    AutoImport,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteTransformResult {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PasteKind>,
}

pub enum ShareInPlayground {}

impl Request for ShareInPlayground {
    type Params = ShareInPlaygroundParams;
    type Result = ShareInPlaygroundResult;
    const METHOD: &'static str = "rover/shareInPlayground";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareInPlaygroundParams {
    pub text_document: TextDocumentIdentifier,
    #[serde(default)]
    pub selection: Option<Range>,
    /// Uploads the code instead of previewing it.
    pub execute: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ShareInPlaygroundResult {
    #[serde(rename_all = "camelCase")]
    Preview {
        code_preview: String,
        has_selection: bool,
        channel: String,
        edition: String,
    },
    Shared {
        url: String,
    },
}

// Files, crates and projects

pub enum CreateFile {}

impl Request for CreateFile {
    type Params = CreateFileParams;
    type Result = CreateFileResult;
    const METHOD: &'static str = "rover/createFile";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFileParams {
    pub directory_uri: Url,
    pub name: String,
    pub attach_to_module: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFileResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_uri: Option<Url>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation_error: Option<String>,
}

pub enum CreateCrate {}

impl Request for CreateCrate {
    type Params = CreateCrateParams;
    type Result = CreateCrateResult;
    const METHOD: &'static str = "rover/createCrate";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCrateParams {
    pub parent_directory_uri: Url,
    pub crate_name: String,
    pub binary: bool,
    pub validate_only: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCrateResult {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_manifest_uri: Option<Url>,
}

pub enum NewProjectTemplates {}

impl Request for NewProjectTemplates {
    type Params = EmptyParams;
    type Result = NewProjectTemplatesResult;
    const METHOD: &'static str = "rover/newProject/templates";
}

/// The parameters of requests without any.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmptyParams {}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectTemplatesResult {
    pub templates: Vec<ProjectTemplate>,
    pub cargo_generate_installed: bool,
    pub detected_toolchain: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTemplate {
    pub id: String,
    pub name: String,
    pub kind: ProjectTemplateKind,
    pub is_default: bool,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectTemplateKind {
    /// Created by `cargo init`.
    Generic,
    /// Created by `cargo generate` from a repository.
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectParams {
    pub parent_dir: String,
    pub project_name: String,
    pub template_id: String,
    #[serde(default)]
    pub custom_url: Option<String>,
    #[serde(default)]
    pub toolchain_path: Option<String>,
}

pub enum NewProjectValidate {}

impl Request for NewProjectValidate {
    type Params = NewProjectParams;
    type Result = NewProjectValidateResult;
    const METHOD: &'static str = "rover/newProject/validate";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectValidateResult {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub need_install_cargo_generate: bool,
}

pub enum NewProjectCreate {}

impl Request for NewProjectCreate {
    type Params = NewProjectParams;
    type Result = NewProjectCreateResult;
    const METHOD: &'static str = "rover/newProject/create";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectCreateResult {
    pub created_path: String,
}

pub enum InstallCargoGenerate {}

impl Request for InstallCargoGenerate {
    type Params = InstallCargoGenerateParams;
    type Result = InstallCargoGenerateResult;
    const METHOD: &'static str = "rover/newProject/installCargoGenerate";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallCargoGenerateParams {
    #[serde(default)]
    pub toolchain_path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallCargoGenerateResult {
    pub success: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
}

// Interactive refactorings

pub use rover_ide::framework::refactoring::{
    ChangeSignatureData, ChangeSignatureInput, ChangeSignatureParameter, ChooserCandidate,
    ExpressionChooserData, ExpressionChooserInput, ExpressionChooserStep, ExtractFunctionData,
    ExtractFunctionInput, ExtractFunctionParameter, ExtractStructFieldsData,
    ExtractStructFieldsInput, ExtractTraitData, ExtractTraitInput, ExtractTraitMember,
    FunctionVisibility, InlineData, InlineInput, InlineMode, InlineSymbolKind, LspLocation,
    LspPosition, LspRange, MemberChooserData, MemberChooserInput, MemberChooserItem, MoveFileEntry,
    MoveFilesData, MoveFilesInput, MoveItemNode, MoveItemsData, MoveItemsInput,
    RefactoringApplyParams, RefactoringApplyResult, RefactoringApplyStatus, RefactoringKind,
    RefactoringPrepareData, RefactoringPrepareResult, RefactoringUserInput,
    RefactoringValidateParams, RefactoringValidateResult,
};

pub enum RefactoringPrepare {}

impl Request for RefactoringPrepare {
    type Params = RefactoringPrepareParams;
    type Result = RefactoringPrepareResult;
    const METHOD: &'static str = "rover/refactoring/prepare";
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

pub enum RefactoringValidate {}

impl Request for RefactoringValidate {
    type Params = RefactoringValidateParams;
    type Result = RefactoringValidateResult;
    const METHOD: &'static str = "rover/refactoring/validate";
}

pub enum RefactoringApply {}

impl Request for RefactoringApply {
    type Params = RefactoringApplyParams;
    type Result = RefactoringApplyResult;
    const METHOD: &'static str = "rover/refactoring/apply";
}

pub enum SuggestedRefactoringApply {}

impl Request for SuggestedRefactoringApply {
    type Params = SuggestedRefactoringApplyParams;
    type Result = SuggestedRefactoringApplyResult;
    const METHOD: &'static str = "rover/suggestedRefactoring/apply";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRefactoringApplyParams {
    pub id: String,
    #[serde(default)]
    pub new_parameter_values: Vec<NewParameterValue>,
}

/// The expression passed at call sites for a parameter added by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewParameterValue {
    pub param_name: String,
    pub expression: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRefactoringApplyResult {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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
    /// Why the feature has its state; absent for features nothing enables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<FeatureSource>,
}

/// Why a feature is enabled or disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureSource {
    /// The user explicitly enabled or disabled the feature.
    User,
    /// The feature is enabled by default.
    Default,
    /// A dependency declaration of another package requests the feature.
    Dependency,
    /// An enabled feature depends on the feature.
    Implied,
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

pub enum CargoAttach {}

impl Request for CargoAttach {
    type Params = ManifestParams;
    type Result = CargoAttachResult;
    const METHOD: &'static str = "rover/cargo/attach";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestParams {
    pub manifest_path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoAttachResult {
    pub attached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub enum CargoDetach {}

impl Request for CargoDetach {
    type Params = ManifestParams;
    type Result = CargoDetachResult;
    const METHOD: &'static str = "rover/cargo/detach";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoDetachResult {
    pub detached: bool,
}

pub enum CargoModifyFeatures {}

impl Request for CargoModifyFeatures {
    type Params = CargoModifyFeaturesParams;
    type Result = CargoModifyFeaturesResult;
    const METHOD: &'static str = "rover/cargo/modifyFeatures";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoModifyFeaturesParams {
    pub manifest_path: String,
    pub package_id: String,
    /// The features to change; all features of the package if empty.
    pub features: Vec<String>,
    pub state: FeatureState,
    /// Forgets the other choices of the user for the package first, so that the features
    /// replace the previously selected ones instead of adding to them.
    #[serde(default)]
    pub exclusive: bool,
}

/// Forgets the features the user enabled or disabled, so that only the default features stay
/// enabled.
pub enum CargoResetFeatures {}

impl Request for CargoResetFeatures {
    type Params = CargoResetFeaturesParams;
    type Result = CargoModifyFeaturesResult;
    const METHOD: &'static str = "rover/cargo/resetFeatures";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoResetFeaturesParams {
    pub manifest_path: String,
    /// The package to reset; all packages of the project if absent.
    #[serde(default)]
    pub package_id: Option<String>,
}

/// The manifests below the attached projects that are not part of them, e.g. crates excluded
/// from the workspace, for the Attach Cargo Project picker.
pub enum CargoAttachCandidates {}

impl Request for CargoAttachCandidates {
    type Params = EmptyParams;
    type Result = Vec<CargoAttachCandidate>;
    const METHOD: &'static str = "rover/cargo/attachCandidates";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoAttachCandidate {
    pub manifest_path: String,
    /// The manifest of the attached project whose directory contains the candidate.
    pub project_manifest_path: String,
    /// Whether the `exclude` list of the workspace names the candidate.
    pub excluded: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoModifyFeaturesResult {
    pub applied: bool,
}

pub enum CargoRunTarget {}

impl Request for CargoRunTarget {
    type Params = CargoRunTargetParams;
    type Result = Option<Runnable>;
    const METHOD: &'static str = "rover/cargo/runTarget";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRunTargetParams {
    pub manifest_path: String,
    pub package_name: String,
    pub target_name: String,
    pub target_kind: CargoTargetKind,
    /// The Cargo profile to build with, overriding `runnables.profile` of the initialization
    /// options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// The Cargo profiles of the workspace of a Cargo project, for the profile selector of the
/// client.
pub enum CargoProfiles {}

impl Request for CargoProfiles {
    type Params = CargoProfilesParams;
    type Result = Vec<CargoProfileInfo>;
    const METHOD: &'static str = "rover/cargo/profiles";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProfilesParams {
    pub manifest_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProfileInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherits: Option<String>,
    pub builtin: bool,
}

/// `textDocument/references` with the classification of the usages Find Usages groups them by.
pub enum FindUsages {}

impl Request for FindUsages {
    type Params = lsp_types::ReferenceParams;
    type Result = Vec<UsageItem>;
    const METHOD: &'static str = "rover/findUsages";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageItem {
    pub location: lsp_types::Location,
    /// The kind of the usage, e.g. `function call` or `type reference`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_type: Option<String>,
    /// Whether the usage is in test code rather than in production code.
    pub is_test: bool,
    #[serde(default)]
    pub is_write: bool,
}

/// The arguments of `rover.toggleCargoFeature`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleCargoFeatureArgs {
    pub manifest_path: String,
    pub package_id: String,
    pub feature: String,
}

/// The arguments of `rover.configureCargoFeatures`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureCargoFeaturesArgs {
    pub manifest_path: String,
    pub package_id: String,
}

// External linter and toolchain

pub enum LinterStatusRequest {}

impl Request for LinterStatusRequest {
    type Params = EmptyParams;
    type Result = LinterStatus;
    const METHOD: &'static str = "rover/linter/status";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinterStatus {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
    pub in_progress: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<u64>,
}

pub enum LinterConfigure {}

impl Request for LinterConfigure {
    type Params = LinterConfigureParams;
    type Result = LinterConfigureResult;
    const METHOD: &'static str = "rover/linter/configure";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinterConfigureParams {
    #[serde(default)]
    pub tool: Option<LinterTool>,
    #[serde(default)]
    pub run_on_the_fly: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinterConfigureResult {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
}

pub enum ToolchainConfigure {}

impl Request for ToolchainConfigure {
    type Params = ToolchainConfigureParams;
    type Result = ToolchainConfigureResult;
    const METHOD: &'static str = "rover/toolchain/configure";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainConfigureParams {
    #[serde(default)]
    pub toolchain_path: Option<String>,
    #[serde(default)]
    pub explicit_path_to_stdlib: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainConfigureResult {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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

// Evcxr console

pub enum ConsoleStart {}

impl Request for ConsoleStart {
    type Params = ConsoleStartParams;
    type Result = ConsoleStartResult;
    const METHOD: &'static str = "rover/console/start";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStartParams {
    #[serde(default)]
    pub manifest_path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStartResult {
    pub session_id: String,
    pub evcxr_installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleSessionParams {
    pub session_id: String,
}

pub enum ConsoleEval {}

impl Request for ConsoleEval {
    type Params = ConsoleEvalParams;
    type Result = ConsoleEvalResult;
    const METHOD: &'static str = "rover/console/eval";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleEvalParams {
    pub session_id: String,
    pub code: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleEvalResult {
    pub accepted: bool,
}

pub enum ConsoleStop {}

impl Request for ConsoleStop {
    type Params = ConsoleSessionParams;
    type Result = ConsoleStopResult;
    const METHOD: &'static str = "rover/console/stop";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStopResult {
    pub stopped: bool,
}

pub enum ConsoleRestart {}

impl Request for ConsoleRestart {
    type Params = ConsoleSessionParams;
    type Result = ConsoleRestartResult;
    const METHOD: &'static str = "rover/console/restart";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleRestartResult {
    pub session_id: String,
}

pub enum ConsoleVariables {}

impl Request for ConsoleVariables {
    type Params = ConsoleSessionParams;
    type Result = ConsoleVariablesResult;
    const METHOD: &'static str = "rover/console/variables";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleVariablesResult {
    pub items: Vec<ConsoleVariable>,
}

/// A declaration of the commands run in a console: a variable, function, type, ...
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleVariable {
    pub name: String,
    pub kind: String,
    pub detail: String,
    pub type_text: String,
    #[serde(default)]
    pub children: Vec<ConsoleVariable>,
}

pub enum ConsoleComplete {}

impl Request for ConsoleComplete {
    type Params = ConsoleCompleteParams;
    type Result = CompletionList;
    const METHOD: &'static str = "rover/console/complete";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleCompleteParams {
    pub session_id: String,
    pub code: String,
    pub position: Position,
}

// Server to client notifications

pub enum CargoProjectsChanged {}

impl Notification for CargoProjectsChanged {
    type Params = CargoProjectsChangedParams;
    const METHOD: &'static str = "rover/cargoProjectsChanged";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProjectsChangedParams {
    pub project_count: u32,
}

pub enum BannerState {}

impl Notification for BannerState {
    type Params = BannerStateParams;
    const METHOD: &'static str = "rover/bannerState";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BannerStateParams {
    pub banners: Vec<Banner>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Banner {
    pub kind: BannerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<Url>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BannerKind {
    NoCargoProjects,
    FileNotInCargoProject,
    NoRustToolchain,
    NoAttachedStdlib,
}

impl BannerKind {
    pub fn message(self) -> &'static str {
        match self {
            BannerKind::NoCargoProjects => "No Cargo projects found.",
            BannerKind::FileNotInCargoProject => "This file does not belong to any Cargo project.",
            BannerKind::NoRustToolchain => "No Rust toolchain configured.",
            BannerKind::NoAttachedStdlib => "Cannot attach standard library sources.",
        }
    }
}

pub enum LinterStatusNotification {}

impl Notification for LinterStatusNotification {
    type Params = LinterStatusParams;
    const METHOD: &'static str = "rover/linterStatus";
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinterStatusParams {
    #[serde(flatten)]
    pub status: LinterStatus,
    /// All of the last five runs were slower than `externalLinter.maxDurationMs`.
    pub slow_run_warning: bool,
}

pub enum SuggestedRefactoringNotification {}

impl Notification for SuggestedRefactoringNotification {
    type Params = SuggestedRefactoringParams;
    const METHOD: &'static str = "rover/suggestedRefactoring";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SuggestedRefactoringParams {
    #[serde(rename_all = "camelCase")]
    Suggested {
        uri: Url,
        range: Range,
        id: String,
        kind: SuggestedRefactoringKind,
        label: String,
        old_signature: String,
        new_signature: String,
        new_parameters: Vec<SuggestedParameter>,
    },
    Cleared {
        uri: Url,
        cleared: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SuggestedRefactoringKind {
    Rename,
    ChangeSignature,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedParameter {
    pub name: String,
    pub ty: String,
}

pub enum ConsoleOutput {}

impl Notification for ConsoleOutput {
    type Params = ConsoleOutputParams;
    const METHOD: &'static str = "rover/consoleOutput";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleOutputParams {
    pub session_id: String,
    pub stream: ConsoleStream,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_finished: Option<ExecutionFinished>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConsoleStream {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionFinished {
    pub success: bool,
}

// cargo-nextest

/// The runnable re-running only the failed tests of a `cargo nextest run`.
pub enum NextestRerunFailed {}

impl Request for NextestRerunFailed {
    type Params = NextestRerunFailedParams;
    type Result = Option<Runnable>;
    const METHOD: &'static str = "rover/nextest/rerunFailed";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextestRerunFailedParams {
    /// The runnable of the previous run, `cargo test` or `cargo nextest run`, whose options
    /// are kept.
    pub runnable: CargoRunnableArgs,
    /// The failed tests.
    #[serde(default)]
    pub failed_tests: Vec<NextestTest>,
    /// The stdout of the previous run in the `libtest-json-plus` format, whose failed tests
    /// are re-run in addition to `failed_tests`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextestTest {
    /// The nextest binary ID, e.g. `http` or `http::bin/server`; empty if unknown.
    #[serde(default)]
    pub binary_id: String,
    /// The path of the test in its crate, e.g. `tests::parses_header`.
    pub test_name: String,
}

/// The processes to start under a debugger to debug the tests of a runnable, from the test
/// binaries `cargo nextest list` builds.
pub enum NextestDebugTargets {}

impl Request for NextestDebugTargets {
    type Params = NextestDebugTargetsParams;
    type Result = Vec<DebugTarget>;
    const METHOD: &'static str = "rover/nextest/debugTargets";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextestDebugTargetsParams {
    /// The runnable whose tests are debugged, `cargo test` or `cargo nextest run`.
    pub runnable: CargoRunnableArgs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugTarget {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<NextestTest>,
    pub program: Utf8PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<Utf8PathBuf>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub environment: IndexMap<String, String>,
}

// Commands

/// Toggles a feature of a workspace package, run by the server.
pub const TOGGLE_CARGO_FEATURE_COMMAND: &str = "rover.toggleCargoFeature";
/// Reloads the Cargo projects, run by the server.
pub const REFRESH_CARGO_COMMAND: &str = "rover.refreshCargo";
/// Offers to enable or disable all features of a package, run by the client.
pub const CONFIGURE_CARGO_FEATURES_COMMAND: &str = "rover.configureCargoFeatures";
/// Opens a URL, run by the client.
pub const OPEN_EXTERNAL_DOC_COMMAND: &str = "rover.openExternalDoc";
/// Opens the dialog of an interactive refactoring, run by the client.
pub const TRIGGER_REFACTORING_COMMAND: &str = "rover.triggerRefactoring";
