//! Two-phase interactive refactorings.

use lsp::{Location, Range, TextDocumentIdentifier, Uri};
use serde::{Deserialize, Serialize};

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
