//! Refactorings: the handler interface replacing IntelliJ-Rust's `RsBaseEditorRefactoringAction`,
//! the plan a refactoring produces, and the headless UI hooks replacing the refactoring dialogs
//! and choosers. Every hook is one step of the two-phase `rover/refactoring/prepare` &
//! `rover/refactoring/apply` protocol, whose JSON schema is defined here as well.

use std::collections::VecDeque;
use std::fmt;

use rover_base::icons::IconKind;
use rover_base::ids::FileId;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_core::psi::element::AnyRsItemElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::{FileSystemEdit, PsiTransaction, PsiTransactionError, WorkspaceEdit};
use rover_syntax::red::{SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEditError;
use serde::{Deserialize, Serialize};

use crate::framework::action::flush_and_commit;
use crate::framework::editor::{Editor, TemplateState};
use crate::framework::hints::{FilePosition, FileRange};

/// A zero-based line and UTF-16 column, LSP's `Position`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct LspPosition {
    pub line: u32,
    pub character: u32,
}

/// LSP's `Range`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LspRange {
    pub start: LspPosition,
    pub end: LspPosition,
}

impl LspRange {
    pub fn from_text_range(line_index: &LineIndex, range: TextRange) -> Option<LspRange> {
        let position = |offset: TextSize| {
            line_index.line_col_utf16(offset).map(|it| LspPosition {
                line: it.line,
                character: it.col,
            })
        };
        Some(LspRange {
            start: position(range.start())?,
            end: position(range.end())?,
        })
    }
}

/// LSP's `TextDocumentIdentifier`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextDocumentIdentifier {
    pub uri: String,
}

/// LSP's `Location`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LspLocation {
    pub uri: String,
    pub range: LspRange,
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

/// The parameters of `rover/refactoring/prepare`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringPrepareParams {
    pub kind: RefactoringKind,
    pub text_document: TextDocumentIdentifier,
    pub selection: LspRange,
    #[serde(default)]
    pub file_uris: Vec<String>,
}

/// The result of `rover/refactoring/prepare`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// The parameters of `rover/refactoring/validate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringValidateParams {
    pub session_id: String,
    pub input: RefactoringUserInput,
}

/// The result of `rover/refactoring/validate`.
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

/// The parameters of `rover/refactoring/apply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringApplyParams {
    pub session_id: String,
    pub input: RefactoringUserInput,
    #[serde(default)]
    pub force_ignore_conflicts: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefactoringApplyStatus {
    Applied,
    NeedsStep,
    Conflicts,
    Error,
}

/// The result of `rover/refactoring/apply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringApplyResult {
    pub status: RefactoringApplyStatus,
    pub next_step: Option<RefactoringPrepareData>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    pub next_selection: Option<LspLocation>,
    #[serde(default)]
    pub linked_edit_ranges: Vec<LspRange>,
    pub error: Option<String>,
}

impl RefactoringApplyResult {
    pub fn applied() -> RefactoringApplyResult {
        RefactoringApplyResult {
            status: RefactoringApplyStatus::Applied,
            next_step: None,
            conflicts: Vec::new(),
            next_selection: None,
            linked_edit_ranges: Vec::new(),
            error: None,
        }
    }

    pub fn needs_step(next_step: RefactoringPrepareData) -> RefactoringApplyResult {
        RefactoringApplyResult {
            status: RefactoringApplyStatus::NeedsStep,
            next_step: Some(next_step),
            ..RefactoringApplyResult::applied()
        }
    }

    pub fn conflicts(conflicts: &[RefactoringConflict]) -> RefactoringApplyResult {
        RefactoringApplyResult {
            status: RefactoringApplyStatus::Conflicts,
            conflicts: conflicts.iter().map(|it| it.message.clone()).collect(),
            ..RefactoringApplyResult::applied()
        }
    }

    pub fn error(message: impl Into<String>) -> RefactoringApplyResult {
        RefactoringApplyResult {
            status: RefactoringApplyStatus::Error,
            error: Some(message.into()),
            ..RefactoringApplyResult::applied()
        }
    }
}

/// The data a refactoring step presents to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

impl RefactoringPrepareData {
    pub fn kind_name(&self) -> &'static str {
        match self {
            RefactoringPrepareData::ChangeSignature(_) => "changeSignature",
            RefactoringPrepareData::ExtractFunction(_) => "extractFunction",
            RefactoringPrepareData::Inline(_) => "inline",
            RefactoringPrepareData::MoveItems(_) => "moveItems",
            RefactoringPrepareData::MoveFiles(_) => "moveFiles",
            RefactoringPrepareData::ExtractTrait(_) => "extractTrait",
            RefactoringPrepareData::ExtractStructFields(_) => "extractStructFields",
            RefactoringPrepareData::MemberChooser(_) => "memberChooser",
            RefactoringPrepareData::ExpressionChooser(_) => "expressionChooser",
            RefactoringPrepareData::CargoNewCrate(_) => "cargoNewCrate",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSignatureParameter {
    /// The index of the parameter in the original signature, `None` for new parameters.
    pub old_index: Option<u32>,
    pub pattern: String,
    pub ty: String,
    /// The expression passed at call sites for a new parameter.
    pub default_value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSignatureData {
    pub name: String,
    pub visibility: String,
    pub allows_visibility_change: bool,
    pub visibility_hints: Vec<String>,
    pub return_type: String,
    pub is_async: bool,
    pub is_unsafe: bool,
    pub parameters: Vec<ChangeSignatureParameter>,
    pub signature_preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FunctionVisibility {
    Private,
    Public,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractFunctionParameter {
    pub id: u32,
    pub name: String,
    /// The rendered type, `None` when unknown.
    pub ty: Option<String>,
    pub selected: bool,
    pub is_mutable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractFunctionData {
    pub suggested_name: String,
    pub visibility: FunctionVisibility,
    pub parameters: Vec<ExtractFunctionParameter>,
    pub signature_preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractFunctionInput {
    pub name: String,
    pub visibility: FunctionVisibility,
    pub parameters: Vec<ExtractFunctionParameter>,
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
pub struct InlineData {
    pub symbol_kind: InlineSymbolKind,
    pub name: String,
    /// Negative when unknown.
    pub occurrences_count: i32,
    pub is_writable: bool,
    pub invoked_on_reference: bool,
    pub allow_inline_this_only: bool,
    pub allow_keep_declaration: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::enum_variant_names)]
pub enum InlineMode {
    InlineAllAndRemove,
    InlineAllAndKeep,
    InlineThisOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineInput {
    pub mode: InlineMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItemsData {
    pub source_file_path: String,
    pub suggested_target_path: String,
    pub nodes: Vec<MoveItemNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItemsInput {
    pub target_path: String,
    /// The ids of the selected leaf nodes.
    pub selected: Vec<u32>,
    pub search_for_references: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveFileEntry {
    pub uri: String,
    pub name: String,
    pub is_directory: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveFilesData {
    pub files: Vec<MoveFileEntry>,
    pub initial_target_dir: String,
    pub has_owning_module: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveFilesInput {
    pub target_dir: String,
    pub search_for_references: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractTraitMember {
    pub id: u32,
    pub label: String,
    pub icon_kind: Option<IconKind>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractTraitData {
    pub suggested_name: String,
    pub members: Vec<ExtractTraitMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractTraitInput {
    pub name: String,
    pub selected: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractStructFieldsData {
    pub suggested_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractStructFieldsInput {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberChooserItem {
    pub id: u32,
    pub label: String,
    pub icon_kind: Option<IconKind>,
    pub selected_by_default: bool,
}

/// A list of members to choose from, used by the generate actions (constructor, getters,
/// setters) and by "Implement members".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberChooserData {
    pub title: String,
    pub parent_name: String,
    pub parent_icon_kind: Option<IconKind>,
    pub allow_empty_selection: bool,
    pub members: Vec<MemberChooserItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberChooserInput {
    pub selected: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExpressionChooserStep {
    TargetExpression,
    Occurrences,
    Scope,
    EnclosingFunction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChooserCandidate {
    pub id: u32,
    pub label: String,
    pub highlight_range: Option<LspRange>,
}

impl ChooserCandidate {
    pub fn new(id: u32, label: impl Into<String>) -> ChooserCandidate {
        ChooserCandidate {
            id,
            label: label.into(),
            highlight_range: None,
        }
    }

    pub fn with_highlight_range(
        mut self,
        line_index: &LineIndex,
        range: TextRange,
    ) -> ChooserCandidate {
        self.highlight_range = LspRange::from_text_range(line_index, range);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionChooserData {
    pub step: ExpressionChooserStep,
    pub title: String,
    pub candidates: Vec<ChooserCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpressionChooserInput {
    pub selected: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoNewCrateData {
    pub parent_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoNewCrateSettings {
    pub binary: bool,
    pub crate_name: String,
}

/// Which occurrences of an expression a refactoring replaces, IntelliJ's
/// `OccurrencesChooser.ReplaceChoice`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReplaceChoice {
    No,
    All,
}

/// A problem a refactoring would cause, shown to the user before applying it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RefactoringConflict {
    pub message: String,
    pub location: Option<FileRange>,
}

impl RefactoringConflict {
    pub fn new(message: impl Into<String>) -> RefactoringConflict {
        RefactoringConflict {
            message: message.into(),
            location: None,
        }
    }

    pub fn at(message: impl Into<String>, location: FileRange) -> RefactoringConflict {
        RefactoringConflict {
            message: message.into(),
            location: Some(location),
        }
    }
}

/// The interaction of refactorings with the user, replacing IntelliJ dialogs and choosers.
///
/// Each step of a refactoring presents [`RefactoringPrepareData`] and gets the answer of the
/// user as [`RefactoringUserInput`] of the same kind, or `None` if the user cancels. The typed
/// hooks ([`ChangeSignatureUi`], [`ExtractFunctionUi`], ...) are implemented on top of
/// [`RefactoringUi::request`] for every UI.
pub trait RefactoringUi {
    fn request(&mut self, data: RefactoringPrepareData) -> Option<RefactoringUserInput>;

    /// Whether to apply a refactoring despite `conflicts`.
    fn confirm_conflicts(&mut self, conflicts: &[RefactoringConflict]) -> bool;
}

/// The user interface of a refactoring run without one: every question is cancelled and every
/// conflict refused.
pub struct NoRefactoringUi;

impl RefactoringUi for NoRefactoringUi {
    fn request(&mut self, _data: RefactoringPrepareData) -> Option<RefactoringUserInput> {
        None
    }

    fn confirm_conflicts(&mut self, _conflicts: &[RefactoringConflict]) -> bool {
        false
    }
}

/// The editor of the file containing `node` among `editors`, created on first use. `None` for
/// trees that are not files.
pub(crate) fn editor_for<'a>(
    editors: &'a mut Vec<(FileId, SyntaxEditor)>,
    node: &SyntaxNode,
) -> Option<&'a mut SyntaxEditor> {
    let file_id = node.file_id()?;
    let index = match editors.iter().position(|(id, _)| *id == file_id) {
        Some(index) => index,
        None => {
            editors.push((file_id, SyntaxEditor::new(node.root())));
            editors.len() - 1
        }
    };
    Some(&mut editors[index].1)
}

fn mismatched_input(data_kind: &str, input: &RefactoringUserInput) {
    tracing::error!("refactoring UI answered a `{data_kind}` step with {input:?}");
}

macro_rules! request_typed {
    ($ui:expr, $variant:ident, $data:expr) => {{
        let data = RefactoringPrepareData::$variant($data);
        let kind = data.kind_name();
        match $ui.request(data)? {
            RefactoringUserInput::$variant(input) => Some(input),
            other => {
                mismatched_input(kind, &other);
                None
            }
        }
    }};
}

/// IntelliJ-Rust's `RsChangeSignatureDialog` hook.
pub trait ChangeSignatureUi {
    fn change_signature(&mut self, data: ChangeSignatureData) -> Option<ChangeSignatureInput>;
}

impl<T: RefactoringUi + ?Sized> ChangeSignatureUi for T {
    fn change_signature(&mut self, data: ChangeSignatureData) -> Option<ChangeSignatureInput> {
        request_typed!(self, ChangeSignature, data)
    }
}

/// IntelliJ-Rust's `ExtractFunctionUi`.
pub trait ExtractFunctionUi {
    fn extract_function(&mut self, data: ExtractFunctionData) -> Option<ExtractFunctionInput>;
}

impl<T: RefactoringUi + ?Sized> ExtractFunctionUi for T {
    fn extract_function(&mut self, data: ExtractFunctionData) -> Option<ExtractFunctionInput> {
        request_typed!(self, ExtractFunction, data)
    }
}

/// IntelliJ-Rust's `ExtractFieldsUi`.
pub trait ExtractFieldsUi {
    fn select_struct_name(&mut self, data: ExtractStructFieldsData) -> Option<String>;
}

impl<T: RefactoringUi + ?Sized> ExtractFieldsUi for T {
    fn select_struct_name(&mut self, data: ExtractStructFieldsData) -> Option<String> {
        request_typed!(self, ExtractStructFields, data).map(|input| input.name)
    }
}

/// IntelliJ-Rust's `StructMemberChooserUi`: chooses fields for the generate actions. Returns
/// the indices of the chosen members, `None` if cancelled.
pub trait StructMemberChooserUi {
    fn select_members(&mut self, data: MemberChooserData) -> Option<Vec<usize>>;
}

impl<T: RefactoringUi + ?Sized> StructMemberChooserUi for T {
    fn select_members(&mut self, data: MemberChooserData) -> Option<Vec<usize>> {
        if data.members.is_empty() {
            return Some(Vec::new());
        }
        let count = data.members.len();
        let input = request_typed!(self, MemberChooser, data)?;
        Some(selected_indices(&input.selected, count))
    }
}

/// IntelliJ-Rust's `TraitMemberChooser`: chooses the trait members to implement. Returns the
/// indices of the chosen members, empty if cancelled.
pub trait TraitMemberChooserUi {
    fn choose_trait_members(&mut self, data: MemberChooserData) -> Vec<usize>;
}

impl<T: RefactoringUi + ?Sized> TraitMemberChooserUi for T {
    fn choose_trait_members(&mut self, data: MemberChooserData) -> Vec<usize> {
        let count = data.members.len();
        let input = (|| request_typed!(self, MemberChooser, data))();
        input
            .map(|input| selected_indices(&input.selected, count))
            .unwrap_or_default()
    }
}

fn selected_indices(ids: &[u32], count: usize) -> Vec<usize> {
    let mut indices: Vec<usize> = ids
        .iter()
        .map(|&id| id as usize)
        .filter(|&index| index < count)
        .collect();
    indices.sort_unstable();
    indices.dedup();
    indices
}

fn choose(ui: &mut (impl RefactoringUi + ?Sized), data: ExpressionChooserData) -> Option<usize> {
    let ids: Vec<u32> = data.candidates.iter().map(|it| it.id).collect();
    let input = request_typed!(ui, ExpressionChooser, data)?;
    ids.iter().position(|&id| id == input.selected)
}

/// IntelliJ-Rust's `ExtractConstantUi`: chooses where to insert an introduced constant.
pub trait ExtractConstantUi {
    fn choose_insertion_point(
        &mut self,
        title: String,
        candidates: Vec<ChooserCandidate>,
    ) -> Option<usize>;
}

impl<T: RefactoringUi + ?Sized> ExtractConstantUi for T {
    fn choose_insertion_point(
        &mut self,
        title: String,
        candidates: Vec<ChooserCandidate>,
    ) -> Option<usize> {
        choose(
            self,
            ExpressionChooserData {
                step: ExpressionChooserStep::Scope,
                title,
                candidates,
            },
        )
    }
}

/// IntelliJ-Rust's `ExtractExpressionUi`: the choosers of the introduce refactorings.
pub trait ExtractExpressionUi {
    fn choose_target(&mut self, title: String, candidates: Vec<ChooserCandidate>) -> Option<usize>;

    fn choose_occurrences(
        &mut self,
        title: String,
        occurrences_count: usize,
    ) -> Option<ReplaceChoice>;

    fn choose_method(&mut self, title: String, candidates: Vec<ChooserCandidate>) -> Option<usize>;
}

impl<T: RefactoringUi + ?Sized> ExtractExpressionUi for T {
    fn choose_target(&mut self, title: String, candidates: Vec<ChooserCandidate>) -> Option<usize> {
        choose(
            self,
            ExpressionChooserData {
                step: ExpressionChooserStep::TargetExpression,
                title,
                candidates,
            },
        )
    }

    fn choose_occurrences(
        &mut self,
        title: String,
        occurrences_count: usize,
    ) -> Option<ReplaceChoice> {
        let candidates = vec![
            ChooserCandidate::new(0, "Replace this occurrence only"),
            ChooserCandidate::new(1, format!("Replace all {occurrences_count} occurrences")),
        ];
        let index = choose(
            self,
            ExpressionChooserData {
                step: ExpressionChooserStep::Occurrences,
                title,
                candidates,
            },
        )?;
        Some(if index == 0 {
            ReplaceChoice::No
        } else {
            ReplaceChoice::All
        })
    }

    fn choose_method(&mut self, title: String, candidates: Vec<ChooserCandidate>) -> Option<usize> {
        choose(
            self,
            ExpressionChooserData {
                step: ExpressionChooserStep::EnclosingFunction,
                title,
                candidates,
            },
        )
    }
}

/// IntelliJ-Rust's `CargoNewCrateUI`.
pub trait CargoNewCrateUi {
    fn select_cargo_crate_settings(
        &mut self,
        data: CargoNewCrateData,
    ) -> Option<CargoNewCrateSettings>;
}

impl<T: RefactoringUi + ?Sized> CargoNewCrateUi for T {
    fn select_cargo_crate_settings(
        &mut self,
        data: CargoNewCrateData,
    ) -> Option<CargoNewCrateSettings> {
        request_typed!(self, CargoNewCrate, data)
    }
}

/// The dialogs of the inline refactorings.
pub trait InlineUi {
    fn choose_inline_mode(&mut self, data: InlineData) -> Option<InlineMode>;
}

impl<T: RefactoringUi + ?Sized> InlineUi for T {
    fn choose_inline_mode(&mut self, data: InlineData) -> Option<InlineMode> {
        request_typed!(self, Inline, data).map(|input| input.mode)
    }
}

/// The dialogs of the move refactorings and of "Extract trait".
pub trait MoveUi {
    fn move_items(&mut self, data: MoveItemsData) -> Option<MoveItemsInput>;

    fn move_files(&mut self, data: MoveFilesData) -> Option<MoveFilesInput>;

    fn extract_trait(&mut self, data: ExtractTraitData) -> Option<ExtractTraitInput>;
}

impl<T: RefactoringUi + ?Sized> MoveUi for T {
    fn move_items(&mut self, data: MoveItemsData) -> Option<MoveItemsInput> {
        request_typed!(self, MoveItems, data)
    }

    fn move_files(&mut self, data: MoveFilesData) -> Option<MoveFilesInput> {
        request_typed!(self, MoveFiles, data)
    }

    fn extract_trait(&mut self, data: ExtractTraitData) -> Option<ExtractTraitInput> {
        request_typed!(self, ExtractTrait, data)
    }
}

type MockResponder = Box<dyn FnMut(&RefactoringPrepareData) -> Option<RefactoringUserInput>>;

/// A [`RefactoringUi`] for tests, replacing IntelliJ-Rust's `withMock*Ui` hooks: answers steps
/// with queued inputs (or a responder function) and records every step and conflict list.
#[derive(Default)]
pub struct MockRefactoringUi {
    responses: VecDeque<Option<RefactoringUserInput>>,
    responder: Option<MockResponder>,
    requests: Vec<RefactoringPrepareData>,
    ignore_conflicts: bool,
    shown_conflicts: Vec<Vec<RefactoringConflict>>,
}

impl MockRefactoringUi {
    pub fn new() -> MockRefactoringUi {
        MockRefactoringUi::default()
    }

    /// Queues the answer to the next step.
    pub fn respond(mut self, input: RefactoringUserInput) -> MockRefactoringUi {
        self.responses.push_back(Some(input));
        self
    }

    /// Queues the cancellation of the next step.
    pub fn cancel(mut self) -> MockRefactoringUi {
        self.responses.push_back(None);
        self
    }

    /// Answers the steps for which no input is queued.
    pub fn with_responder(
        mut self,
        responder: impl FnMut(&RefactoringPrepareData) -> Option<RefactoringUserInput> + 'static,
    ) -> MockRefactoringUi {
        self.responder = Some(Box::new(responder));
        self
    }

    /// Applies refactorings despite conflicts; by default they are refused.
    pub fn ignoring_conflicts(mut self) -> MockRefactoringUi {
        self.ignore_conflicts = true;
        self
    }

    pub fn requests(&self) -> &[RefactoringPrepareData] {
        &self.requests
    }

    pub fn shown_conflicts(&self) -> &[Vec<RefactoringConflict>] {
        &self.shown_conflicts
    }

    pub fn has_pending_responses(&self) -> bool {
        !self.responses.is_empty()
    }
}

impl fmt::Debug for MockRefactoringUi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockRefactoringUi")
            .field("responses", &self.responses)
            .field("requests", &self.requests)
            .field("ignore_conflicts", &self.ignore_conflicts)
            .field("shown_conflicts", &self.shown_conflicts)
            .finish_non_exhaustive()
    }
}

impl RefactoringUi for MockRefactoringUi {
    fn request(&mut self, data: RefactoringPrepareData) -> Option<RefactoringUserInput> {
        let response = match self.responses.pop_front() {
            Some(response) => response,
            None => match &mut self.responder {
                Some(responder) => responder(&data),
                None => panic!(
                    "no mock response for a `{}` refactoring step",
                    data.kind_name()
                ),
            },
        };
        self.requests.push(data);
        response
    }

    fn confirm_conflicts(&mut self, conflicts: &[RefactoringConflict]) -> bool {
        self.shown_conflicts.push(conflicts.to_vec());
        self.ignore_conflicts
    }
}

/// A member of a type or module in member selection lists, IntelliJ-Rust's `RsMemberInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMemberInfo {
    pub member: AnyRsItemElement,
    pub is_checked: bool,
    /// `mod name` for modules, the plain-text signature for other items.
    pub display_name: String,
}

impl RsMemberInfo {
    pub fn new(
        member: AnyRsItemElement,
        is_checked: bool,
        display_name: impl Into<String>,
    ) -> RsMemberInfo {
        RsMemberInfo {
            member,
            is_checked,
            display_name: display_name.into(),
        }
    }
}

/// The result of a refactoring: the edits of the code and of the file system, where the caret
/// and selection end up and the ranges the user edits together afterwards.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefactoringPlan {
    pub edit: WorkspaceEdit,
    pub caret: Option<FilePosition>,
    pub selection: Option<FileRange>,
    pub linked_ranges: Vec<FileRange>,
    pub conflicts: Vec<RefactoringConflict>,
}

impl RefactoringPlan {
    pub fn create_file(&mut self, path: VfsPath, text: impl Into<String>) {
        self.edit.add_file_system_edit(FileSystemEdit::Create {
            path,
            text: text.into(),
        });
    }

    pub fn move_file(&mut self, from: VfsPath, to: VfsPath) {
        self.edit
            .add_file_system_edit(FileSystemEdit::Move { from, to });
    }

    pub fn delete_file(&mut self, path: VfsPath) {
        self.edit
            .add_file_system_edit(FileSystemEdit::Delete { path });
    }
}

/// Everything a refactoring needs: the database, the editor it was invoked in, the file of the
/// editor, the UI and the transaction accumulating its edits.
pub struct RefactoringContext<'a> {
    pub db: &'a RoverDb,
    pub editor: &'a mut Editor,
    pub file: RsFileBase,
    pub ui: &'a mut dyn RefactoringUi,
    pub transaction: PsiTransaction,
    conflicts: Vec<RefactoringConflict>,
}

impl<'a> RefactoringContext<'a> {
    pub fn new(
        db: &'a RoverDb,
        editor: &'a mut Editor,
        file: RsFileBase,
        ui: &'a mut dyn RefactoringUi,
    ) -> RefactoringContext<'a> {
        RefactoringContext {
            db,
            editor,
            file,
            ui,
            transaction: PsiTransaction::new(),
            conflicts: Vec::new(),
        }
    }

    /// Asks the user whether to proceed despite `conflicts`; returns `true` if there are none.
    /// Refused conflicts are recorded in the plan.
    pub fn check_conflicts(&mut self, conflicts: Vec<RefactoringConflict>) -> bool {
        if conflicts.is_empty() {
            return true;
        }
        let proceed = self.ui.confirm_conflicts(&conflicts);
        if !proceed {
            self.conflicts.extend(conflicts);
        }
        proceed
    }

    /// Applies the pending modifications to the database, see [`ActionContext::commit`].
    ///
    /// [`ActionContext::commit`]: crate::framework::action::ActionContext::commit
    pub fn commit(&mut self) -> Result<(), PsiTransactionError> {
        flush_and_commit(self.db, Some(&mut *self.editor), &mut self.transaction)
    }

    pub fn finish(self) -> Result<RefactoringPlan, TextEditError> {
        let file_id = self.editor.file_id();
        let mut transaction = self.transaction;
        if self.editor.document().is_modified() {
            transaction.add_file_edit(file_id, self.editor.take_pending_edit())?;
        }
        let linked_ranges = self
            .editor
            .template_linked_ranges()
            .into_iter()
            .map(|range| FileRange { file_id, range })
            .collect();
        Ok(RefactoringPlan {
            edit: transaction.into_workspace_edit(),
            caret: Some(FilePosition {
                file_id,
                offset: self.editor.caret_offset(),
            }),
            selection: self
                .editor
                .selection_range()
                .map(|range| FileRange { file_id, range }),
            linked_ranges,
            conflicts: self.conflicts,
        })
    }

    pub fn template_state(&self) -> Option<&TemplateState> {
        self.editor.template_state()
    }
}

/// An editor refactoring, IntelliJ-Rust's `RsBaseEditorRefactoringAction`.
pub trait RefactoringHandler: Send + Sync {
    /// Whether the refactoring is available for `element`, the leaf at the caret.
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool;

    fn invoke(&self, ctx: &mut RefactoringContext<'_>);
}

/// Runs `handler` in `ctx`, producing its plan.
pub fn run_refactoring(
    handler: &dyn RefactoringHandler,
    mut ctx: RefactoringContext<'_>,
) -> Result<RefactoringPlan, TextEditError> {
    handler.invoke(&mut ctx);
    ctx.finish()
}
