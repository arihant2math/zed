//! Typed models for the `rover/*` LSP extension methods and the server-to-client custom
//! notifications that `rover-lsp` sends to Zed.

use lsp::{
    CompletionList, Location, LocationLink, Position, Range, TextDocumentIdentifier,
    TextDocumentPositionParams, Uri,
};
use project::lsp_store::lsp_ext_command::Runnable;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// A custom request understood by `rover-lsp`.
pub trait RoverRequest {
    type Params: Serialize + Send + 'static;
    type Result: DeserializeOwned + Send + 'static;
    const METHOD: &'static str;
}

/// A custom notification exchanged with `rover-lsp`, in either direction.
pub trait RoverNotification {
    type Params: Serialize + DeserializeOwned + Send + 'static;
    const METHOD: &'static str;
}

macro_rules! requests {
    ($($(#[$meta:meta])* $name:ident: $method:literal, $params:ty => $result:ty;)*) => {
        $(
            $(#[$meta])*
            pub enum $name {}

            impl RoverRequest for $name {
                type Params = $params;
                type Result = $result;
                const METHOD: &'static str = $method;
            }
        )*
    };
}

macro_rules! notifications {
    ($($(#[$meta:meta])* $name:ident: $method:literal, $params:ty;)*) => {
        $(
            $(#[$meta])*
            pub enum $name {}

            impl RoverNotification for $name {
                type Params = $params;
                const METHOD: &'static str = $method;
            }
        )*
    };
}

requests! {
    ExpandMacro: "rover/expandMacro", ExpandMacroParams => Option<MacroExpansion>;
    GotoSuper: "rover/gotoSuper", TextDocumentPositionParams => GotoSuperResult;
    ExpressionType: "rover/expressionType", ExpressionTypeParams => ExpressionTypeResult;
    JoinLines: "rover/joinLines", JoinLinesParams => EditResult;
    MoveStatement: "rover/moveStatement", MoveStatementParams => EditResult;
    SmartEnter: "rover/smartEnter", TextDocumentPositionParams => SmartEnterResult;
    SurroundWithList: "rover/surroundWith/list", SurroundWithListParams => SurroundWithListResult;
    SurroundWithApply: "rover/surroundWith/apply", SurroundWithApplyParams => EditResult;
    PasteTransform: "rover/pasteTransform", PasteTransformParams => PasteTransformResult;
    ShareInPlayground: "rover/shareInPlayground", ShareInPlaygroundParams => ShareInPlaygroundResult;

    CreateFile: "rover/createFile", CreateFileParams => CreateFileResult;
    CreateCrate: "rover/createCrate", CreateCrateParams => CreateCrateResult;
    NewProjectTemplates: "rover/newProject/templates", EmptyParams => NewProjectTemplatesResult;
    NewProjectValidate: "rover/newProject/validate", NewProjectParams => NewProjectValidateResult;
    NewProjectCreate: "rover/newProject/create", NewProjectParams => NewProjectCreateResult;
    InstallCargoGenerate: "rover/newProject/installCargoGenerate", InstallCargoGenerateParams => InstallCargoGenerateResult;

    RefactoringPrepare: "rover/refactoring/prepare", RefactoringPrepareParams => RefactoringPrepareResult;
    RefactoringValidate: "rover/refactoring/validate", RefactoringValidateParams => RefactoringValidateResult;
    RefactoringApply: "rover/refactoring/apply", RefactoringApplyParams => RefactoringApplyResult;
    SuggestedRefactoringApply: "rover/suggestedRefactoring/apply", SuggestedRefactoringApplyParams => SuggestedRefactoringApplyResult;

    CargoWorkspace: "rover/cargo/workspace", EmptyParams => CargoWorkspaceResult;
    CargoRefresh: "rover/cargo/refresh", CargoRefreshParams => CargoRefreshResult;
    CargoAttach: "rover/cargo/attach", CargoManifestParams => CargoAttachResult;
    CargoDetach: "rover/cargo/detach", CargoManifestParams => CargoDetachResult;
    CargoModifyFeatures: "rover/cargo/modifyFeatures", CargoModifyFeaturesParams => CargoModifyFeaturesResult;
    CargoRunTarget: "rover/cargo/runTarget", CargoRunTargetParams => Option<Runnable>;
    GetLinterStatus: "rover/linter/status", EmptyParams => LinterStatusResult;
    ConfigureLinter: "rover/linter/configure", ConfigureLinterParams => ConfigureLinterResult;
    ConfigureToolchain: "rover/toolchain/configure", ConfigureToolchainParams => ConfigureToolchainResult;

    SsrPredefined: "rover/ssr/predefined", EmptyParams => SsrPredefinedResult;
    SsrSearch: "rover/ssr/search", SsrSearchParams => SsrSearchResult;
    SsrReplace: "rover/ssr/replace", SsrReplaceParams => SsrReplaceResult;

    ConsoleStart: "rover/console/start", ConsoleStartParams => ConsoleStartResult;
    ConsoleEval: "rover/console/eval", ConsoleEvalParams => ConsoleEvalResult;
    ConsoleStop: "rover/console/stop", ConsoleSessionParams => ConsoleStopResult;
    ConsoleRestart: "rover/console/restart", ConsoleSessionParams => ConsoleRestartResult;
    ConsoleVariables: "rover/console/variables", ConsoleSessionParams => ConsoleVariablesResult;
    ConsoleComplete: "rover/console/complete", ConsoleCompleteParams => CompletionList;
}

notifications! {
    CargoProjectsChanged: "rover/cargoProjectsChanged", CargoProjectsChangedParams;
    BannerState: "rover/bannerState", BannerStateParams;
    LinterStatusChanged: "rover/linterStatus", LinterStatusParams;
    SuggestedRefactoringChanged: "rover/suggestedRefactoring", SuggestedRefactoringUpdate;
    ConsoleOutput: "rover/consoleOutput", ConsoleOutputParams;

    RunFlycheck: "rust-analyzer/runFlycheck", RunFlycheckParams;
    CancelFlycheck: "rust-analyzer/cancelFlycheck", ();
    ClearFlycheck: "rust-analyzer/clearFlycheck", ();
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmptyParams {}

// A. Macro expansion

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandMacroParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
    pub recursive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MacroKind {
    MacroCall,
    Derive,
    Attribute,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroExpansion {
    pub title: String,
    pub macro_name: String,
    pub macro_kind: MacroKind,
    pub expansion: String,
    pub can_expand_further: bool,
    #[serde(default)]
    pub error: Option<String>,
}

// B. Navigation, type inspection & editing actions

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GotoSuperResult {
    #[serde(default)]
    pub locations: Vec<LocationLink>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionTypeParams {
    pub text_document: TextDocumentIdentifier,
    pub position: Position,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Range>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionTypeResult {
    #[serde(default)]
    pub expressions: Vec<ExpressionTypeInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionTypeInfo {
    pub range: Range,
    pub text: String,
    pub ty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coerced_ty: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deref_ty: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinLinesParams {
    pub text_document: TextDocumentIdentifier,
    pub ranges: Vec<Range>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveStatementParams {
    pub text_document: TextDocumentIdentifier,
    pub selection: Range,
    pub direction: MoveDirection,
}

/// Result of the editing requests that mutate the document through `workspace/applyEdit`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditResult {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Range>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartEnterResult {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurroundWithListParams {
    pub text_document: TextDocumentIdentifier,
    pub selection: Range,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurrounderCategory {
    Expression,
    Statement,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurrounderItem {
    pub id: String,
    pub label: String,
    pub category: SurrounderCategory,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurroundWithListResult {
    #[serde(default)]
    pub items: Vec<SurrounderItem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurroundWithApplyParams {
    pub text_document: TextDocumentIdentifier,
    pub selection: Range,
    pub surrounder_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteTransformMode {
    Auto,
    JsonToStruct,
    AutoImport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteTransformKind {
    JsonToStruct,
    AutoImport,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteTransformParams {
    pub text_document: TextDocumentIdentifier,
    pub range: Range,
    pub pasted_text: String,
    pub mode: PasteTransformMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteTransformResult {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PasteTransformKind>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareInPlaygroundParams {
    pub text_document: TextDocumentIdentifier,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Range>,
    pub execute: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ShareInPlaygroundResult {
    /// Response to `execute: false`.
    Preview(PlaygroundPreview),
    /// Response to `execute: true`.
    Shared(PlaygroundShared),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaygroundPreview {
    pub code_preview: String,
    pub has_selection: bool,
    /// The release channel of the toolchain: `stable`, `beta` or `nightly`.
    pub channel: String,
    pub edition: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaygroundShared {
    pub url: String,
}

// C. File, crate & new project generation

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFileParams {
    pub directory_uri: Uri,
    pub name: String,
    pub attach_to_module: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFileResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_uri: Option<Uri>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCrateParams {
    pub parent_directory_uri: Uri,
    pub crate_name: String,
    pub binary: bool,
    pub validate_only: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCrateResult {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_manifest_uri: Option<Uri>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectTemplateKind {
    Generic,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTemplate {
    pub id: String,
    pub name: String,
    pub kind: ProjectTemplateKind,
    pub is_default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectTemplatesResult {
    #[serde(default)]
    pub templates: Vec<ProjectTemplate>,
    pub cargo_generate_installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_toolchain: Option<String>,
}

/// Parameters shared by `rover/newProject/validate` and `rover/newProject/create`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectParams {
    pub parent_dir: String,
    pub project_name: String,
    pub template_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolchain_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectValidateResult {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub need_install_cargo_generate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectCreateResult {
    pub created_path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallCargoGenerateParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolchain_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallCargoGenerateResult {
    pub success: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
}

// D. Two-phase interactive refactorings

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringPrepareParams {
    pub kind: RefactoringKind,
    pub text_document: TextDocumentIdentifier,
    pub selection: Range,
    #[serde(default)]
    pub file_uris: Vec<Uri>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RefactoringPrepareResult {
    #[serde(rename_all = "camelCase")]
    Ready {
        session_id: String,
        data: RefactoringPrepareData,
    },
    Error {
        error: String,
    },
}

/// The base image of an icon shown next to an item in refactoring dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconKind {
    Rust,
    RustFile,
    MainRs,
    ModRs,
    FinalMark,
    StaticMark,
    TestMark,
    DocsMark,
    FeatureCheckedMark,
    FeatureUncheckedMark,
    FeaturesSettings,
    Crate,
    Module,
    Trait,
    Struct,
    Union,
    Enum,
    TypeAlias,
    Impl,
    Function,
    Macro,
    Macro2,
    ProcMacro,
    Constant,
    MutStatic,
    Method,
    Attribute,
    MutArgument,
    MutBinding,
    Field,
    EnumVariant,
    MacroExpansion,
    VisibilitySort,
    Implemented,
    ImplementingMethod,
    OverridingMethod,
    RecursiveCall,
    Repl,
    CargoGenerate,
    WasmPack,
    Gear,
    GearOff,
    GearAnimated,
    #[serde(other)]
    Unknown,
}

/// The data a refactoring step presents to the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RefactoringPrepareData {
    ChangeSignature(ChangeSignatureData),
    ExtractFunction(ExtractFunctionData),
    Inline(InlineData),
    MoveItems(MoveItemsData),
    MoveFiles(MoveFilesData),
    ExtractTrait(ExtractTraitData),
    ExtractStructFields(ExtractStructFieldsData),
    MemberChooser(MemberChooserData),
    ExpressionChooser(ExpressionChooserData),
    CargoNewCrate(CargoNewCrateData),
}

/// The answer of the user to a refactoring step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RefactoringUserInput {
    ChangeSignature(ChangeSignatureInput),
    ExtractFunction(ExtractFunctionInput),
    Inline(InlineInput),
    MoveItems(MoveItemsInput),
    MoveFiles(MoveFilesInput),
    ExtractTrait(ExtractTraitInput),
    ExtractStructFields(ExtractStructFieldsInput),
    MemberChooser(MemberChooserInput),
    ExpressionChooser(ExpressionChooserInput),
    CargoNewCrate(CargoNewCrateSettings),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSignatureParameter {
    /// Index of the parameter in the original signature; `None` for newly added parameters.
    pub old_index: Option<u32>,
    pub pattern: String,
    pub ty: String,
    /// The expression passed at call sites for a new parameter.
    #[serde(default)]
    pub default_value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSignatureData {
    pub name: String,
    pub visibility: String,
    pub allows_visibility_change: bool,
    #[serde(default)]
    pub visibility_hints: Vec<String>,
    pub return_type: String,
    pub is_async: bool,
    pub is_unsafe: bool,
    #[serde(default)]
    pub parameters: Vec<ChangeSignatureParameter>,
    pub signature_preview: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSignatureInput {
    pub name: String,
    pub visibility: String,
    /// Empty for `()`.
    pub return_type: String,
    pub is_async: bool,
    pub is_unsafe: bool,
    pub parameters: Vec<ChangeSignatureParameter>,
}

impl ChangeSignatureData {
    /// The input that leaves the signature unchanged.
    pub fn unchanged_input(&self) -> ChangeSignatureInput {
        ChangeSignatureInput {
            name: self.name.clone(),
            visibility: self.visibility.clone(),
            return_type: self.return_type.clone(),
            is_async: self.is_async,
            is_unsafe: self.is_unsafe,
            parameters: self.parameters.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FunctionVisibility {
    Private,
    Public,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractFunctionParameter {
    pub id: u32,
    pub name: String,
    /// The rendered type, `None` when unknown.
    pub ty: Option<String>,
    pub selected: bool,
    pub is_mutable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractFunctionData {
    pub suggested_name: String,
    pub visibility: FunctionVisibility,
    #[serde(default)]
    pub parameters: Vec<ExtractFunctionParameter>,
    pub signature_preview: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractFunctionInput {
    pub name: String,
    pub visibility: FunctionVisibility,
    pub parameters: Vec<ExtractFunctionParameter>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InlineSymbolKind {
    Function,
    Method,
    TypeAlias,
    Variable,
    Constant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineData {
    pub symbol_kind: InlineSymbolKind,
    pub name: String,
    /// Negative when the number of occurrences is unknown.
    pub occurrences_count: i32,
    pub is_writable: bool,
    pub invoked_on_reference: bool,
    pub allow_inline_this_only: bool,
    pub allow_keep_declaration: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InlineMode {
    InlineAllAndRemove,
    InlineAllAndKeep,
    InlineThisOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineInput {
    pub mode: InlineMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItemNode {
    pub id: u32,
    pub label: String,
    pub kind: String,
    pub icon_kind: Option<IconKind>,
    pub is_helper_group: bool,
    pub selected: bool,
    #[serde(default)]
    pub children: Vec<MoveItemNode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItemsData {
    pub source_file_path: String,
    pub suggested_target_path: String,
    #[serde(default)]
    pub nodes: Vec<MoveItemNode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItemsInput {
    pub target_path: String,
    /// The ids of the selected leaf nodes.
    pub selected: Vec<u32>,
    pub search_for_references: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveFileEntry {
    /// The `file://` URL of the entry; the path in it is not percent-encoded.
    pub uri: String,
    pub name: String,
    pub is_directory: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveFilesData {
    #[serde(default)]
    pub files: Vec<MoveFileEntry>,
    pub initial_target_dir: String,
    pub has_owning_module: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveFilesInput {
    pub target_dir: String,
    pub search_for_references: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractTraitMember {
    pub id: u32,
    pub label: String,
    pub icon_kind: Option<IconKind>,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractTraitData {
    pub suggested_name: String,
    #[serde(default)]
    pub members: Vec<ExtractTraitMember>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractTraitInput {
    pub name: String,
    pub selected: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractStructFieldsData {
    pub suggested_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractStructFieldsInput {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberChooserItem {
    pub id: u32,
    pub label: String,
    pub icon_kind: Option<IconKind>,
    pub selected_by_default: bool,
}

/// Members to choose from for Generate Constructor/Getter/Setter and Implement Members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberChooserData {
    pub title: String,
    pub parent_name: String,
    pub parent_icon_kind: Option<IconKind>,
    pub allow_empty_selection: bool,
    #[serde(default)]
    pub members: Vec<MemberChooserItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberChooserInput {
    pub selected: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExpressionChooserStep {
    TargetExpression,
    Occurrences,
    Scope,
    EnclosingFunction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChooserCandidate {
    pub id: u32,
    pub label: String,
    pub highlight_range: Option<Range>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionChooserData {
    pub step: ExpressionChooserStep,
    pub title: String,
    #[serde(default)]
    pub candidates: Vec<ChooserCandidate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionChooserInput {
    pub selected: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoNewCrateData {
    pub parent_dir: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoNewCrateSettings {
    pub binary: bool,
    pub crate_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringValidateParams {
    pub session_id: String,
    pub input: RefactoringUserInput,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringApplyParams {
    pub session_id: String,
    pub input: RefactoringUserInput,
    #[serde(default)]
    pub force_ignore_conflicts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefactoringApplyStatus {
    Applied,
    NeedsStep,
    Conflicts,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringApplyResult {
    pub status: RefactoringApplyStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step: Option<RefactoringPrepareData>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_selection: Option<Location>,
    #[serde(default)]
    pub linked_edit_ranges: Vec<Range>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewParameterValue {
    pub param_name: String,
    pub expression: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRefactoringApplyParams {
    pub id: String,
    #[serde(default)]
    pub new_parameter_values: Vec<NewParameterValue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRefactoringApplyResult {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// E. Cargo workspace, features, linter & toolchain

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CargoProjectStatusKind {
    UpToDate,
    NeedsUpdate,
    UpdateFailed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProjectStatus {
    pub kind: CargoProjectStatusKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoTarget {
    pub name: String,
    pub kind: CargoTargetKind,
    pub crate_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_command: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureState {
    Enabled,
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoFeature {
    pub name: String,
    pub state: FeatureState,
    #[serde(default)]
    pub deps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoPackage {
    pub id: String,
    pub name: String,
    pub manifest_path: String,
    #[serde(default)]
    pub targets: Vec<CargoTarget>,
    #[serde(default)]
    pub features: Vec<CargoFeature>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProject {
    pub manifest_path: String,
    pub presentable_name: String,
    pub status: CargoProjectStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_package: Option<CargoPackage>,
    #[serde(default)]
    pub workspace_members: Vec<CargoPackage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoWorkspaceResult {
    #[serde(default)]
    pub projects: Vec<CargoProject>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRefreshParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRefreshResult {
    pub started: bool,
}

/// Parameters shared by `rover/cargo/attach` and `rover/cargo/detach`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoManifestParams {
    pub manifest_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoAttachResult {
    pub attached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoDetachResult {
    pub detached: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoModifyFeaturesParams {
    pub manifest_path: String,
    pub package_id: String,
    pub features: Vec<String>,
    pub state: FeatureState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoModifyFeaturesResult {
    pub applied: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRunTargetParams {
    pub manifest_path: String,
    pub package_name: String,
    pub target_name: String,
    pub target_kind: CargoTargetKind,
}

/// Toggles a feature of a workspace package; executed by the server.
pub const TOGGLE_CARGO_FEATURE_COMMAND: &str = "rover.toggleCargoFeature";
/// Reloads the Cargo projects; executed by the server.
pub const REFRESH_CARGO_COMMAND: &str = "rover.refreshCargo";
/// Offers to enable or disable all features of a package; handled by the client.
pub const CONFIGURE_CARGO_FEATURES_COMMAND: &str = "rover.configureCargoFeatures";
/// Opens a URL; handled by the client.
pub const OPEN_EXTERNAL_DOC_COMMAND: &str = "rover.openExternalDoc";
/// Opens the dialog of an interactive refactoring; handled by the client.
pub const TRIGGER_REFACTORING_COMMAND: &str = "rover.triggerRefactoring";

/// The argument of [`TOGGLE_CARGO_FEATURE_COMMAND`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleCargoFeatureArgs {
    pub manifest_path: String,
    pub package_id: String,
    pub feature: String,
}

/// The argument of [`CONFIGURE_CARGO_FEATURES_COMMAND`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureCargoFeaturesArgs {
    pub manifest_path: String,
    pub package_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinterTool {
    CargoCheck,
    Clippy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinterStatusResult {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
    pub in_progress: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureLinterParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<LinterTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_on_the_fly: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureLinterResult {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureToolchainParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolchain_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit_path_to_stdlib: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureToolchainResult {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// F. Structural search & replace

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrTemplate {
    pub id: String,
    pub name: String,
    pub search_pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace_pattern: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrPredefinedResult {
    #[serde(default)]
    pub templates: Vec<SsrTemplate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SsrScope {
    Workspace,
    CurrentFile,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrSearchParams {
    pub search_pattern: String,
    pub scope: SsrScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_document: Option<TextDocumentIdentifier>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrMatch {
    pub id: String,
    pub uri: Uri,
    pub range: Range,
    pub preview_line: String,
    pub line_number: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrSearchResult {
    #[serde(default)]
    pub matches: Vec<SsrMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrReplaceParams {
    pub search_pattern: String,
    pub replace_pattern: String,
    pub match_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrReplaceResult {
    pub replaced_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}

// G. Evcxr Rust REPL console

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStartParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStartResult {
    pub session_id: String,
    pub evcxr_installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleEvalParams {
    pub session_id: String,
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleEvalResult {
    pub accepted: bool,
}

/// Parameters shared by `rover/console/{stop,restart,variables}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleSessionParams {
    pub session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStopResult {
    pub stopped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleRestartResult {
    pub session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleVariable {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub type_text: String,
    #[serde(default)]
    pub children: Vec<ConsoleVariable>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleVariablesResult {
    #[serde(default)]
    pub items: Vec<ConsoleVariable>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleCompleteParams {
    pub session_id: String,
    pub code: String,
    pub position: Position,
}

// H. Server -> client notifications (and the flycheck notifications sent to the server)

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProjectsChangedParams {
    pub project_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BannerKind {
    NoCargoProjects,
    FileNotInCargoProject,
    NoRustToolchain,
    NoAttachedStdlib,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BannerInfo {
    pub kind: BannerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<Uri>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BannerStateParams {
    #[serde(default)]
    pub banners: Vec<BannerInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinterStatusParams {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
    pub in_progress: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<u64>,
    #[serde(default)]
    pub slow_run_warning: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SuggestedRefactoringKind {
    Rename,
    ChangeSignature,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewParameter {
    pub name: String,
    pub ty: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SuggestedRefactoringUpdate {
    Suggested(SuggestedRefactoring),
    Cleared(SuggestedRefactoringCleared),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRefactoring {
    pub uri: Uri,
    pub range: Range,
    pub id: String,
    pub kind: SuggestedRefactoringKind,
    pub label: String,
    pub old_signature: String,
    pub new_signature: String,
    #[serde(default)]
    pub new_parameters: Vec<NewParameter>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRefactoringCleared {
    pub uri: Uri,
    pub cleared: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConsoleStream {
    Stdout,
    Stderr,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionFinished {
    pub success: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleOutputParams {
    pub session_id: String,
    pub stream: ConsoleStream,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_finished: Option<ExecutionFinished>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunFlycheckParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_document: Option<TextDocumentIdentifier>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn strip_nulls(value: Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .filter(|(_, value)| !value.is_null())
                    .map(|(key, value)| (key, strip_nulls(value)))
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.into_iter().map(strip_nulls).collect()),
            value => value,
        }
    }

    /// Deserializes `json` as `T`, serializes it back and checks that nothing but `null`
    /// fields changed.
    fn round_trip<T: Serialize + DeserializeOwned>(json: Value) -> T {
        let parsed: T = serde_json::from_value(json.clone()).unwrap();
        let reserialized = serde_json::to_value(&parsed).unwrap();
        assert_eq!(strip_nulls(reserialized), strip_nulls(json));
        parsed
    }

    fn range(line: u32, start: u32, end: u32) -> Value {
        json!({
            "start": { "line": line, "character": start },
            "end": { "line": line, "character": end },
        })
    }

    #[test]
    fn method_names() {
        assert_eq!(ExpandMacro::METHOD, "rover/expandMacro");
        assert_eq!(SurroundWithList::METHOD, "rover/surroundWith/list");
        assert_eq!(NewProjectCreate::METHOD, "rover/newProject/create");
        assert_eq!(RefactoringPrepare::METHOD, "rover/refactoring/prepare");
        assert_eq!(CargoModifyFeatures::METHOD, "rover/cargo/modifyFeatures");
        assert_eq!(ConsoleComplete::METHOD, "rover/console/complete");
        assert_eq!(BannerState::METHOD, "rover/bannerState");
        assert_eq!(RunFlycheck::METHOD, "rust-analyzer/runFlycheck");
    }

    #[test]
    fn expand_macro() {
        let params = ExpandMacroParams {
            text_document: TextDocumentIdentifier::new("file:///a/src/lib.rs".parse().unwrap()),
            position: Position::new(3, 4),
            recursive: false,
            step: Some(2),
        };
        assert_eq!(
            serde_json::to_value(&params).unwrap(),
            json!({
                "textDocument": { "uri": "file:///a/src/lib.rs" },
                "position": { "line": 3, "character": 4 },
                "recursive": false,
                "step": 2,
            })
        );
        round_trip::<ExpandMacroParams>(serde_json::to_value(&params).unwrap());

        let result: MacroExpansion = round_trip(json!({
            "title": "First level expansion of foo!",
            "macroName": "foo",
            "macroKind": "macroCall",
            "expansion": "fn generated() {}",
            "canExpandFurther": true,
            "error": null,
        }));
        assert_eq!(result.macro_kind, MacroKind::MacroCall);
        assert!(result.can_expand_further);

        let failed: MacroExpansion = round_trip(json!({
            "title": "Expansion of #[derive(Debug)]",
            "macroName": "Debug",
            "macroKind": "derive",
            "expansion": "",
            "canExpandFurther": false,
            "error": "Macro expansion is disabled",
        }));
        assert_eq!(failed.error.as_deref(), Some("Macro expansion is disabled"));

        let missing: <ExpandMacro as RoverRequest>::Result =
            serde_json::from_value(Value::Null).unwrap();
        assert_eq!(missing, None);
    }

    #[test]
    fn navigation_and_editing() {
        let result: ExpressionTypeResult = round_trip(json!({
            "expressions": [{
                "range": range(3, 8, 15),
                "text": "foo.bar",
                "ty": "String",
                "coercedTy": "&str",
                "derefTy": "str",
            }],
        }));
        assert_eq!(result.expressions[0].coerced_ty.as_deref(), Some("&str"));

        round_trip::<GotoSuperResult>(json!({ "locations": [] }));
        round_trip::<MoveStatementParams>(json!({
            "textDocument": { "uri": "file:///a.rs" },
            "selection": range(1, 0, 4),
            "direction": "left",
        }));
        round_trip::<JoinLinesParams>(json!({
            "textDocument": { "uri": "file:///a.rs" },
            "ranges": [range(1, 0, 0), range(4, 2, 2)],
        }));
        round_trip::<EditResult>(json!({ "applied": true, "selection": range(2, 1, 1) }));
        round_trip::<SmartEnterResult>(json!({
            "applied": true,
            "position": { "line": 1, "character": 2 },
        }));
        let items: SurroundWithListResult = round_trip(json!({
            "items": [{ "id": "if", "label": "if", "category": "statement" }],
        }));
        assert_eq!(items.items[0].category, SurrounderCategory::Statement);
        round_trip::<SurroundWithApplyParams>(json!({
            "textDocument": { "uri": "file:///a.rs" },
            "selection": range(1, 0, 4),
            "surrounderId": "if",
        }));
        round_trip::<PasteTransformParams>(json!({
            "textDocument": { "uri": "file:///a.rs" },
            "range": range(1, 0, 0),
            "pastedText": "{\"a\": 1}",
            "mode": "jsonToStruct",
        }));
        round_trip::<PasteTransformResult>(json!({ "applied": true, "kind": "autoImport" }));
    }

    #[test]
    fn share_in_playground_result_shapes() {
        let preview: ShareInPlaygroundResult = round_trip(json!({
            "codePreview": "fn main() {}",
            "hasSelection": false,
            "channel": "nightly",
            "edition": "2021",
        }));
        assert!(matches!(
            preview,
            ShareInPlaygroundResult::Preview(PlaygroundPreview { ref channel, .. })
                if channel == "nightly"
        ));
        let shared: ShareInPlaygroundResult =
            round_trip(json!({ "url": "https://play.rust-lang.org/?gist=abc" }));
        assert!(matches!(shared, ShareInPlaygroundResult::Shared(_)));
    }

    #[test]
    fn file_crate_and_project_generation() {
        round_trip::<CreateFileParams>(json!({
            "directoryUri": "file:///a/src",
            "name": "util",
            "attachToModule": true,
        }));
        round_trip::<CreateFileResult>(json!({ "validationError": "invalid name" }));
        round_trip::<CreateCrateParams>(json!({
            "parentDirectoryUri": "file:///a",
            "crateName": "foo",
            "binary": false,
            "validateOnly": true,
        }));
        round_trip::<CreateCrateResult>(json!({
            "valid": true,
            "createdManifestUri": "file:///a/foo/Cargo.toml",
        }));

        let templates: NewProjectTemplatesResult = round_trip(json!({
            "templates": [
                { "id": "bin", "name": "Binary (application)", "kind": "generic", "isDefault": true, "url": null },
                { "id": "proc-macro", "name": "Procedural Macro", "kind": "custom", "isDefault": true,
                  "url": "https://github.com/intellij-rust/rust-procmacro-quickstart-template" },
            ],
            "cargoGenerateInstalled": true,
            "detectedToolchain": "/home/user/.cargo/bin",
        }));
        assert_eq!(templates.templates[1].kind, ProjectTemplateKind::Custom);

        round_trip::<NewProjectParams>(json!({
            "parentDir": "/home/user",
            "projectName": "demo",
            "templateId": "wasm-pack",
            "customUrl": "https://github.com/rustwasm/wasm-pack-template",
            "toolchainPath": "/home/user/.cargo/bin",
        }));
        round_trip::<NewProjectValidateResult>(json!({
            "valid": false,
            "error": "cargo-generate is not installed",
            "needInstallCargoGenerate": true,
        }));
        round_trip::<NewProjectCreateResult>(json!({ "createdPath": "/home/user/demo" }));
        round_trip::<InstallCargoGenerateResult>(json!({ "success": false, "stderr": "boom" }));
        assert_eq!(
            serde_json::to_value(InstallCargoGenerateParams::default()).unwrap(),
            json!({})
        );
    }

    #[test]
    fn refactoring_prepare_params_and_responses() {
        round_trip::<RefactoringPrepareParams>(json!({
            "kind": "moveFiles",
            "textDocument": { "uri": "file:///a/src/foo.rs" },
            "selection": range(0, 0, 0),
            "fileUris": ["file:///a/src/foo.rs"],
        }));

        let error: RefactoringPrepareResult =
            round_trip(json!({ "error": "Cannot refactor here" }));
        assert!(matches!(error, RefactoringPrepareResult::Error { .. }));

        let prepared: RefactoringPrepareResult = round_trip(json!({
            "sessionId": "s1",
            "data": {
                "kind": "changeSignature",
                "name": "foo",
                "visibility": "pub",
                "allowsVisibilityChange": true,
                "visibilityHints": ["", "pub", "pub(crate)", "pub(super)"],
                "returnType": "",
                "isAsync": false,
                "isUnsafe": false,
                "parameters": [
                    { "oldIndex": 0, "pattern": "a", "ty": "i32", "defaultValue": "" },
                    { "oldIndex": null, "pattern": "p1", "ty": "", "defaultValue": "0" },
                ],
                "signaturePreview": "pub fn foo(a: i32, p1)",
            },
        }));
        let RefactoringPrepareResult::Ready {
            data: RefactoringPrepareData::ChangeSignature(data),
            ..
        } = prepared
        else {
            panic!("expected change signature data");
        };
        assert_eq!(data.parameters[1].old_index, None);
    }

    #[test]
    fn refactoring_prepare_data_variants() {
        let cases = [
            json!({
                "kind": "extractFunction",
                "suggestedName": "extracted",
                "visibility": "private",
                "parameters": [
                    { "id": 0, "name": "x", "ty": "i32", "selected": true, "isMutable": false },
                    { "id": 1, "name": "y", "ty": null, "selected": false, "isMutable": true },
                ],
                "signaturePreview": "fn extracted(x: i32)",
            }),
            json!({
                "kind": "inline",
                "symbolKind": "typeAlias",
                "name": "Alias",
                "occurrencesCount": -1,
                "isWritable": true,
                "invokedOnReference": true,
                "allowInlineThisOnly": false,
                "allowKeepDeclaration": true,
            }),
            json!({
                "kind": "moveItems",
                "sourceFilePath": "/a/src/lib.rs",
                "suggestedTargetPath": "/a/src/lib.rs",
                "nodes": [{
                    "id": 0, "label": "struct Foo and impls", "kind": "group", "iconKind": null,
                    "isHelperGroup": true, "selected": true,
                    "children": [{
                        "id": 1, "label": "struct Foo", "kind": "struct", "iconKind": "Struct",
                        "isHelperGroup": false, "selected": true, "children": [],
                    }],
                }],
            }),
            json!({
                "kind": "moveFiles",
                "files": [
                    { "uri": "file:///a/src/foo.rs", "name": "foo.rs", "isDirectory": false },
                    { "uri": "file:///a/my src/bar", "name": "bar", "isDirectory": true },
                ],
                "initialTargetDir": "/a/src",
                "hasOwningModule": true,
            }),
            json!({
                "kind": "extractTrait",
                "suggestedName": "Trait",
                "members": [{ "id": 0, "label": "fn foo(&self)", "iconKind": "Method", "selected": false }],
            }),
            json!({ "kind": "extractStructFields", "suggestedName": "Extracted" }),
            json!({
                "kind": "memberChooser",
                "title": "Select Fields",
                "parentName": "Foo",
                "parentIconKind": "Struct",
                "allowEmptySelection": false,
                "members": [{ "id": 0, "label": "a: i32", "iconKind": "Field", "selectedByDefault": true }],
            }),
            json!({
                "kind": "expressionChooser",
                "step": "enclosingFunction",
                "title": "Choose function",
                "candidates": [
                    { "id": 0, "label": "fn foo", "highlightRange": range(2, 0, 9) },
                    { "id": 1, "label": "fn main", "highlightRange": null },
                ],
            }),
            json!({ "kind": "cargoNewCrate", "parentDir": "/a" }),
        ];
        for case in cases {
            round_trip::<RefactoringPrepareData>(case);
        }

        let unknown_icon: MemberChooserItem = serde_json::from_value(json!({
            "id": 0, "label": "x", "iconKind": "SomethingNew", "selectedByDefault": false,
        }))
        .unwrap();
        assert_eq!(unknown_icon.icon_kind, Some(IconKind::Unknown));
    }

    #[test]
    fn refactoring_input_validate_and_apply() {
        let inputs = [
            json!({
                "kind": "changeSignature",
                "name": "foo",
                "visibility": "",
                "returnType": "u8",
                "isAsync": true,
                "isUnsafe": false,
                "parameters": [{ "oldIndex": 1, "pattern": "b", "ty": "u8", "defaultValue": "" }],
            }),
            json!({
                "kind": "extractFunction",
                "name": "extracted",
                "visibility": "public",
                "parameters": [{ "id": 0, "name": "x", "ty": "i32", "selected": true, "isMutable": true }],
            }),
            json!({ "kind": "inline", "mode": "inlineThisOnly" }),
            json!({
                "kind": "moveItems",
                "targetPath": "/a/src/bar.rs",
                "selected": [1],
                "searchForReferences": true,
            }),
            json!({ "kind": "moveFiles", "targetDir": "/a/other", "searchForReferences": false }),
            json!({ "kind": "extractTrait", "name": "Trait", "selected": [0] }),
            json!({ "kind": "extractStructFields", "name": "Extracted" }),
            json!({ "kind": "memberChooser", "selected": [0, 1] }),
            json!({ "kind": "expressionChooser", "selected": 2 }),
            json!({ "kind": "cargoNewCrate", "binary": true, "crateName": "foo" }),
        ];
        for input in inputs {
            round_trip::<RefactoringUserInput>(input);
        }

        round_trip::<RefactoringValidateParams>(json!({
            "sessionId": "s1",
            "input": { "kind": "extractStructFields", "name": "Extracted" },
        }));
        round_trip::<RefactoringValidateResult>(json!({
            "valid": true,
            "signaturePreview": "fn foo()",
            "warning": "File will not be included in module tree after move.",
        }));
        round_trip::<RefactoringApplyParams>(json!({
            "sessionId": "s1",
            "input": { "kind": "inline", "mode": "inlineAllAndRemove" },
            "forceIgnoreConflicts": true,
        }));

        let applied: RefactoringApplyResult = round_trip(json!({
            "status": "applied",
            "nextStep": null,
            "conflicts": [],
            "nextSelection": { "uri": "file:///a.rs", "range": range(1, 4, 5) },
            "linkedEditRanges": [range(1, 4, 5), range(2, 8, 9)],
            "error": null,
        }));
        assert_eq!(applied.status, RefactoringApplyStatus::Applied);
        assert_eq!(applied.linked_edit_ranges.len(), 2);

        let needs_step: RefactoringApplyResult = round_trip(json!({
            "status": "needsStep",
            "conflicts": [],
            "linkedEditRanges": [],
            "nextStep": {
                "kind": "expressionChooser",
                "step": "occurrences",
                "title": "Occurrences",
                "candidates": [{ "id": 0, "label": "Replace all 3 occurrences", "highlightRange": null }],
            },
        }));
        assert!(matches!(
            needs_step.next_step,
            Some(RefactoringPrepareData::ExpressionChooser(_))
        ));

        let conflicts: RefactoringApplyResult = round_trip(json!({
            "status": "conflicts",
            "conflicts": ["Function `foo` is private and will become inaccessible from `bar.rs`"],
            "linkedEditRanges": [],
        }));
        assert_eq!(conflicts.conflicts.len(), 1);

        round_trip::<SuggestedRefactoringApplyParams>(json!({
            "id": "r1",
            "newParameterValues": [{ "paramName": "x", "expression": "0" }],
        }));
        round_trip::<SuggestedRefactoringApplyResult>(json!({ "applied": true }));
    }

    #[test]
    fn cargo_workspace() {
        let package = json!({
            "id": "my-app 0.1.0",
            "name": "my-app",
            "manifestPath": "/w/Cargo.toml",
            "targets": [
                { "name": "my-app", "kind": "exampleBin", "crateRoot": "/w/src/main.rs", "launchCommand": "run" },
                { "name": "build-script-build", "kind": "customBuild", "crateRoot": "/w/build.rs" },
            ],
            "features": [{ "name": "default", "state": "enabled", "deps": ["serde"] }],
        });
        let result: CargoWorkspaceResult = round_trip(json!({
            "projects": [{
                "manifestPath": "/w/Cargo.toml",
                "presentableName": "my-workspace",
                "status": { "kind": "updateFailed", "reason": "cargo metadata failed" },
                "rootPackage": package,
                "workspaceMembers": [package],
            }],
        }));
        let project = &result.projects[0];
        assert_eq!(project.status.kind, CargoProjectStatusKind::UpdateFailed);
        let root = project.root_package.as_ref().unwrap();
        assert_eq!(root.targets[0].kind, CargoTargetKind::ExampleBin);
        assert_eq!(root.features[0].state, FeatureState::Enabled);

        round_trip::<CargoWorkspaceResult>(json!({
            "projects": [{
                "manifestPath": "/w/Cargo.toml",
                "presentableName": "virtual",
                "status": { "kind": "upToDate", "reason": null },
                "rootPackage": null,
                "workspaceMembers": [],
            }],
        }));
        assert_eq!(
            serde_json::to_value(EmptyParams::default()).unwrap(),
            json!({})
        );
        round_trip::<CargoRefreshParams>(json!({ "manifestPath": "/w/Cargo.toml" }));
        round_trip::<CargoRefreshResult>(json!({ "started": true }));
        round_trip::<CargoManifestParams>(json!({ "manifestPath": "/w/Cargo.toml" }));
        round_trip::<CargoAttachResult>(json!({ "attached": false, "error": "not a manifest" }));
        round_trip::<CargoDetachResult>(json!({ "detached": true }));
        round_trip::<CargoModifyFeaturesParams>(json!({
            "manifestPath": "/w/Cargo.toml",
            "packageId": "my-app 0.1.0",
            "features": ["a", "b"],
            "state": "disabled",
        }));
        round_trip::<CargoModifyFeaturesResult>(json!({ "applied": true }));
        round_trip::<CargoRunTargetParams>(json!({
            "manifestPath": "/w/Cargo.toml",
            "packageName": "my-app",
            "targetName": "my-app",
            "targetKind": "bin",
        }));
    }

    #[test]
    fn cargo_command_arguments() {
        let toggle: ToggleCargoFeatureArgs = round_trip(json!({
            "manifestPath": "/a/Cargo.toml",
            "packageId": "my-app 0.1.0",
            "feature": "serde",
        }));
        assert_eq!(toggle.feature, "serde");
        let configure: ConfigureCargoFeaturesArgs = round_trip(json!({
            "manifestPath": "/a/Cargo.toml",
            "packageId": "my-app 0.1.0",
        }));
        assert_eq!(configure.package_id, "my-app 0.1.0");
    }

    #[test]
    fn cargo_run_target_result_is_a_runnable() {
        let runnable: <CargoRunTarget as RoverRequest>::Result = serde_json::from_value(json!({
            "label": "cargo run --package my-app --bin my-app",
            "kind": "cargo",
            "args": {
                "cwd": "/w",
                "cargoArgs": ["run", "--package", "my-app", "--bin", "my-app"],
                "executableArgs": [],
            },
        }))
        .unwrap();
        assert_eq!(
            runnable.unwrap().label,
            "cargo run --package my-app --bin my-app"
        );
        let missing: <CargoRunTarget as RoverRequest>::Result =
            serde_json::from_value(Value::Null).unwrap();
        assert!(missing.is_none());
    }

    #[test]
    fn linter_and_toolchain() {
        round_trip::<LinterStatusResult>(json!({
            "tool": "cargoCheck",
            "runOnTheFly": true,
            "inProgress": false,
            "lastDurationMs": 1200,
        }));
        round_trip::<ConfigureLinterParams>(json!({ "tool": "clippy" }));
        round_trip::<ConfigureLinterParams>(json!({ "runOnTheFly": false }));
        assert_eq!(
            serde_json::to_value(ConfigureLinterParams::default()).unwrap(),
            json!({})
        );
        round_trip::<ConfigureLinterResult>(json!({ "tool": "clippy", "runOnTheFly": false }));
        round_trip::<ConfigureToolchainParams>(json!({
            "toolchainPath": "/home/user/.cargo/bin",
            "explicitPathToStdlib": "/rust/library",
        }));
        round_trip::<ConfigureToolchainResult>(json!({ "valid": false, "error": "no stdlib" }));
    }

    #[test]
    fn structural_search_and_replace() {
        round_trip::<SsrPredefinedResult>(json!({
            "templates": [
                { "id": "unwrap", "name": "Unwrap to ?", "searchPattern": "$a.unwrap()", "replacePattern": "$a?" },
                { "id": "any", "name": "Any call", "searchPattern": "$f($a)" },
            ],
        }));
        round_trip::<SsrSearchParams>(json!({
            "searchPattern": "$a.unwrap()",
            "scope": "currentFile",
            "textDocument": { "uri": "file:///a.rs" },
        }));
        round_trip::<SsrSearchParams>(json!({ "searchPattern": "$a", "scope": "workspace" }));
        round_trip::<SsrSearchResult>(json!({
            "matches": [{
                "id": "m0", "uri": "file:///a.rs", "range": range(4, 4, 15),
                "previewLine": "    x.unwrap();", "lineNumber": 5,
            }],
        }));
        round_trip::<SsrSearchResult>(json!({ "matches": [], "parseError": "unexpected token" }));
        round_trip::<SsrReplaceParams>(json!({
            "searchPattern": "$a.unwrap()",
            "replacePattern": "$a?",
            "matchIds": ["m0"],
        }));
        round_trip::<SsrReplaceResult>(json!({ "replacedCount": 3 }));
    }

    #[test]
    fn console() {
        round_trip::<ConsoleStartParams>(json!({}));
        round_trip::<ConsoleStartResult>(json!({
            "sessionId": "c1",
            "evcxrInstalled": false,
            "error": "evcxr not found",
        }));
        round_trip::<ConsoleEvalParams>(json!({ "sessionId": "c1", "code": "let x = 1;" }));
        round_trip::<ConsoleEvalResult>(json!({ "accepted": true }));
        round_trip::<ConsoleSessionParams>(json!({ "sessionId": "c1" }));
        round_trip::<ConsoleStopResult>(json!({ "stopped": true }));
        round_trip::<ConsoleRestartResult>(json!({ "sessionId": "c2" }));
        let variables: ConsoleVariablesResult = round_trip(json!({
            "items": [{
                "name": "p", "kind": "variable", "detail": "", "typeText": "Point",
                "children": [{ "name": "x", "kind": "field", "detail": "1", "typeText": "i32", "children": [] }],
            }],
        }));
        assert_eq!(variables.items[0].children[0].type_text, "i32");
        round_trip::<ConsoleCompleteParams>(json!({
            "sessionId": "c1",
            "code": "let y = x.",
            "position": { "line": 0, "character": 10 },
        }));
        let completions: <ConsoleComplete as RoverRequest>::Result =
            serde_json::from_value(json!({ "isIncomplete": false, "items": [{ "label": "abs" }] }))
                .unwrap();
        assert_eq!(completions.items[0].label, "abs");
    }

    #[test]
    fn server_notifications() {
        round_trip::<CargoProjectsChangedParams>(json!({ "projectCount": 2 }));

        let banners: BannerStateParams = round_trip(json!({
            "banners": [
                { "kind": "noCargoProjects", "message": "No Cargo projects found." },
                { "kind": "fileNotInCargoProject", "uri": "file:///a/src/x.rs", "message": "Not in a project" },
                { "kind": "noRustToolchain", "message": "No toolchain" },
                { "kind": "noAttachedStdlib", "message": "No stdlib" },
            ],
        }));
        assert_eq!(banners.banners[1].kind, BannerKind::FileNotInCargoProject);
        assert!(banners.banners[0].uri.is_none());

        let linter: LinterStatusParams = round_trip(json!({
            "tool": "clippy",
            "runOnTheFly": true,
            "inProgress": true,
            "slowRunWarning": false,
        }));
        assert_eq!(linter.tool, LinterTool::Clippy);
        let sparse: LinterStatusParams = serde_json::from_value(json!({
            "tool": "clippy", "inProgress": true, "runOnTheFly": true,
        }))
        .unwrap();
        assert!(!sparse.slow_run_warning);

        let suggested: SuggestedRefactoringUpdate = round_trip(json!({
            "uri": "file:///a.rs",
            "range": range(1, 3, 6),
            "id": "r1",
            "kind": "changeSignature",
            "label": "Update usages",
            "oldSignature": "fn foo()",
            "newSignature": "fn foo(x: i32)",
            "newParameters": [{ "name": "x", "ty": "i32" }],
        }));
        assert!(matches!(
            suggested,
            SuggestedRefactoringUpdate::Suggested(_)
        ));
        let cleared: SuggestedRefactoringUpdate =
            round_trip(json!({ "uri": "file:///a.rs", "cleared": true }));
        assert!(matches!(cleared, SuggestedRefactoringUpdate::Cleared(_)));

        let output: ConsoleOutputParams = round_trip(json!({
            "sessionId": "c1",
            "stream": "system",
            "text": "",
            "executionFinished": { "success": true },
        }));
        assert_eq!(
            output.execution_finished,
            Some(ExecutionFinished { success: true })
        );

        round_trip::<RunFlycheckParams>(json!({ "textDocument": { "uri": "file:///a.rs" } }));
        assert_eq!(
            serde_json::to_value(RunFlycheckParams::default()).unwrap(),
            json!({})
        );
        assert_eq!(serde_json::to_value(()).unwrap(), Value::Null);
    }
}
