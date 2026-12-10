//! The seam between the harness and the semantic engine.
//!
//! The harness is built before name resolution, type inference, macro expansion and the IDE
//! features exist, so it reaches them through [`TestEngineHooks`]. Every hook has a default
//! implementation failing with [`HookError::Unwired`]; the engine wiring overrides them with the
//! concrete `CrateGraphService`, `DefMapService`, `MacroExpansionManager`, `RsInferenceContext`,
//! `rover-ide` and `rover-toml` implementations and installs itself with [`set_engine_hooks`].

use std::fmt;
use std::sync::{Arc, RwLock};

use rover_base::ids::FileId;
use rover_base::openapiext::Testmark;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_cargo::toolchain::CargoCommandLine;
use rover_core::utils::evaluation::ThreeValuedLogic;
use rover_db::RoverDb;
use rover_ide::framework::suggested_refactoring::{ErrorLevel, Signature, TextFragment};
use rover_ide::framework::{
    Annotation, Editor, FoldingDescriptor, InlayHintKind, LineMarkerInfo, ParameterInfo,
    StructureViewElement,
};
use rover_ide::runconfig::buildtool::{
    BuildEvent, BuildEventId, BuildProgress, CargoBuildResult, EventResult,
};
use rover_ide::runconfig::command::CargoCommandConfiguration;
use rover_ide::runconfig::test::ServiceMessageBuilder;
use rover_ide::template::postfix::editable::RsPostfixTemplateExpressionCondition;
use rover_ide::typing::paste::Transferable;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxNode;
use smol_str::SmolStr;

use crate::fixture::TestFixture;
use crate::markers::HintMarker;

/// Why a hook could not do its job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookError {
    /// The engine part behind the hook is not wired into the harness yet.
    Unwired(&'static str),
    /// The engine has no counterpart of what the test asks for, e.g. an intention that is not
    /// ported.
    Unsupported(String),
    /// The hook ran and failed, e.g. an unknown intention id.
    Failed(String),
    /// The refactoring found conflicts and was refused, `ConflictsInTestsException`.
    Conflicts(Vec<String>),
}

impl fmt::Display for HookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HookError::Unwired(hook) => write!(f, "engine hook `{hook}` is not wired"),
            HookError::Unsupported(message) => f.write_str(message),
            HookError::Failed(message) => f.write_str(message),
            HookError::Conflicts(conflicts) => f.write_str(&conflicts.join("\n")),
        }
    }
}

impl std::error::Error for HookError {}

pub type HookResult<T> = Result<T, HookError>;

/// Unwraps a hook result. An unwired hook panics with the [`HookError`] itself as payload, so
/// that the JSON corpus runner can tell missing engine parts from test failures.
#[track_caller]
pub fn expect_hook<T>(result: HookResult<T>) -> T {
    match result {
        Ok(value) => value,
        Err(error @ (HookError::Unwired(_) | HookError::Unsupported(_))) => {
            std::panic::panic_any(error)
        }
        Err(HookError::Failed(message)) => panic!("{message}"),
        Err(error @ HookError::Conflicts(_)) => panic!("{error}"),
    }
}

/// Which macro calls are expanded, `MacroExpansionScope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MacroExpansionScope {
    #[default]
    All,
    Workspace,
    None,
}

/// The element a reference resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedElement {
    /// The element itself; `None` for directories (`mod foo;` resolving to `foo/`).
    pub key: Option<NodeKey>,
    /// The file the element is in, or its macro call is in for expanded elements
    /// (`contextualFile`), or the directory itself.
    pub file: VfsPath,
    /// The package the element belongs to, as `name version`, for `TestProject` checks.
    pub package: Option<String>,
    pub text: String,
}

/// A usage found by find usages: the element of the reference with its usage type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundUsage {
    pub file: VfsPath,
    pub offset: TextSize,
    /// The type the usage type providers give the usage (`RsUsageTypeProvider`, or
    /// `CargoTomlUsageTypeProvider` for usages of Cargo features), `None` if it has no type.
    pub usage_type: Option<String>,
}

/// What `FindUsagesManager.doFindUsages` shows in a usage view for the find usages handler of
/// an element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageViewContent {
    /// `UsageViewPresentation.targetsNodeText`: the capitalized `UsageViewUtil.getType` of the
    /// element.
    pub targets_node_text: String,
    /// The presentable texts of the usage targets, the primary and secondary elements of the
    /// handler.
    pub targets: Vec<String>,
    /// The usages, with the offset of the referenced range (`UsageInfo.navigationOffset`).
    pub usages: Vec<FoundUsage>,
}

/// An entry of a code vision provider: its `longPresentation` at the range the provider
/// computed for the element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeVisionLens {
    pub provider_id: SmolStr,
    pub range: TextRange,
    pub text: String,
}

/// The outcome of resolving the reference at an offset, `PsiReference.resolve` plus
/// `RsReference.multiResolve`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveOutcome {
    /// There is no reference at the offset.
    NoReference,
    Unresolved,
    Resolved(ResolvedElement),
    /// Several candidates and no single result.
    Ambiguous(Vec<ResolvedElement>),
}

/// A variant of `reference.multiResolve()` of a reference element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiResolveVariant {
    pub element: ResolvedElement,
    /// `reference.isReferenceTo(element)`.
    pub is_reference_to: bool,
}

/// A reference element with what its reference multi-resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiResolvedReference {
    /// The text of the reference element.
    pub text: String,
    /// The variants of `reference.multiResolve()`; `None` if the element has no reference.
    pub variants: Option<Vec<MultiResolveVariant>>,
}

/// How `RsTypeResolvingTest` renders the type of a type reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TypeRenderMode {
    /// `render(useAliasNames = false, skipUnchangedDefaultGenericArguments = false)`.
    #[default]
    Default,
    /// `renderInsertionSafe(includeLifetimeArguments = true,
    /// skipUnchangedDefaultGenericArguments = false)`.
    WithLifetimes,
    /// `render(useAliasNames = true, skipUnchangedDefaultGenericArguments = false)`.
    WithAliasNames,
}

/// The dataflow analysis a `MirDataflowTestBase` subclass runs over the MIR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirDataflowAnalysis {
    /// `MaybeUninitializedPlaces(MoveData.gatherMoves(body))`.
    MaybeUninitializedPlaces,
    /// `Borrows(BorrowSet.build(body, localsAreInvalidatedAtExit, MoveData.gatherMoves(body)), emptyMap())`.
    Borrows,
}

/// The element a documentation link is resolved in the context of: the `psiClass` that
/// `findElementInEditor` looks for at the marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocLinkContext {
    /// `RsNamedElement`: the innermost named element containing the offset.
    NamedElement,
    /// `PsiElement`: the leaf element at the offset.
    Leaf,
}

/// The parameter info handler of an `RsParameterInfoHandlerTestBase` subclass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParameterInfoHandlerKind {
    /// `RsParameterInfoHandler`: the arguments of a call.
    Call,
    /// `RsGenericParameterInfoHandler`: the type arguments of a path.
    Generic,
    /// `RsStructLiteralParameterInfoHandler`: the fields of a struct literal.
    StructLiteral,
}

impl ParameterInfoHandlerKind {
    /// The kind of the handler class named `name`, e.g. `RsGenericParameterInfoHandler`.
    pub fn from_class(name: &str) -> Option<ParameterInfoHandlerKind> {
        match name {
            "RsParameterInfoHandler" => Some(ParameterInfoHandlerKind::Call),
            "RsGenericParameterInfoHandler" => Some(ParameterInfoHandlerKind::Generic),
            "RsStructLiteralParameterInfoHandler" => Some(ParameterInfoHandlerKind::StructLiteral),
            _ => None,
        }
    }
}

/// The rendered types of a type reference, `RsTypeResolvingTest.testType`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeReferenceTypes {
    /// The type of the type reference itself.
    pub ty: String,
    /// For a path type with a known type resolving to a generic declaration: the type of the
    /// type reference re-rendered with `PsiSubstitutingPsiRenderer` (with the path's
    /// `pathPsiSubst`), parsed again and placed into the context of the original one.
    pub reconstructed: Option<String>,
}

/// An element found by its PSI class with what its reference resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceElement {
    /// The text of the element.
    pub text: String,
    /// [`ResolveOutcome::NoReference`] if the element has no reference.
    pub resolved: ResolveOutcome,
}

/// The annotators and inspections taking part in highlighting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HighlightRequest {
    /// Annotator class names, e.g. `RsErrorAnnotator`. In unit tests annotators only run when
    /// enabled (`AnnotatorBase.enableAnnotator`), so an empty list runs none of them.
    pub annotators: Vec<SmolStr>,
    /// Inspection short names or class names, e.g. `RsUnresolvedReferenceInspection`.
    pub inspections: Vec<SmolStr>,
    /// `@BatchMode`: highlighting as in batch inspection runs.
    pub batch_mode: bool,
    /// Options of the inspections, overriding their defaults.
    pub inspection_options: Vec<InspectionOption>,
}

/// A rainbow highlight, `RainbowHighlighter.RAINBOW_ELEMENT`: an identifier colored with one of
/// the colors of the rainbow highlighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RainbowHighlight {
    pub range: TextRange,
    /// The index of the color among the colors of the highlighter.
    pub color_index: usize,
}

/// An option of an inspection, e.g. `ignoreWithoutQuickFix` of
/// `RsUnresolvedReferenceInspection`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectionOption {
    /// The inspection short name or class name.
    pub inspection: SmolStr,
    /// The Kotlin name of the option property.
    pub name: SmolStr,
    pub value: serde_json::Value,
}

/// What `completeBasic` produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompletionOutcome {
    /// The only variant was inserted into the editor.
    Inserted,
    /// The lookup shows these variants, by lookup string, in presentation order.
    Lookup(Vec<CompletionVariant>),
}

/// A completion variant as shown in the lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionVariant {
    pub lookup_string: String,
    pub presentable_text: String,
    pub tail_text: Option<String>,
    pub type_text: Option<String>,
    /// The kind of the item's `psiElement`, if it has one.
    pub psi_element: Option<SyntaxKind>,
}

/// The element whose adjustments are asked for, `RsExpr` or a shorthand `RsStructLiteralField`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdjustedElement {
    Expr,
    StructLiteralField,
}

/// The kind of an `Adjustment`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdjustmentKind {
    NeverToAny,
    /// A builtin dereference.
    Deref,
    /// A dereference through `Deref`.
    OverloadedDeref,
    /// A dereference through `DerefMut`.
    OverloadedDerefMut,
    BorrowReference,
    BorrowPointer,
    MutToConstPointer,
    Unsize,
    ClosureFnPointer,
    ReifyFnPointer,
    UnsafeFnPointer,
}

/// An `Adjustment` with its target type rendered like `Ty.toString()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdjustmentInfo {
    pub kind: AdjustmentKind,
    pub target: String,
}

/// The kind of a `Categorization`, named like its Kotlin class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategorizationKind {
    Rvalue,
    StaticItem,
    Local,
    Deref,
    Field,
    Index,
    Pattern,
    Downcast,
}

/// A `MutabilityCategory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutabilityCategoryKind {
    Immutable,
    Declared,
    Inherited,
}

/// The parts of a `Cmt` checked by `RsMemoryCategorizationTest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CmtInfo {
    pub category: Option<CategorizationKind>,
    pub mutability_category: MutabilityCategoryKind,
}

/// An element checked by `RsLivenessTest`: its kind, its range and the text of the expression
/// statement containing it (`ancestorOrSelf<RsExprStmt>()`), if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivenessElement {
    pub kind: SyntaxKind,
    pub range: TextRange,
    pub expr_stmt_text: Option<String>,
}

/// The path expression at a marker of `RsLivenessTest` and the liveness of the function
/// containing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivenessAtPathExpr {
    pub path_expr: LivenessElement,
    /// `RsFunction.liveness.lastUsages.values`, in the order of the bindings; `None` if the
    /// function has no liveness.
    pub last_usages: Option<Vec<Vec<LivenessElement>>>,
}

/// A refactoring invocation: the kind and its options, e.g. `inline` with
/// `{"mode": "all"}`, `move_top_level_items` with `{"target_file": url, "target_offset": 10}` or
/// `{"target_file_path": url}`, or
/// `implement_members` with `{"chooser": [{"member": "f()", "by_default": true,
/// "is_selected": true}]}` (the expected rows of the mocked trait member chooser).
#[derive(Debug, Clone, PartialEq)]
pub struct RefactoringRequest {
    pub kind: SmolStr,
    pub options: serde_json::Value,
}

/// The procedural macro attribute of an `RsAttrProcMacroOwner`, `ProcMacroAttribute`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcMacroAttributeKind {
    Derive,
    /// The attribute macro call with the text of its path and its index among the attributes.
    Attr {
        path: String,
        index: usize,
    },
}

/// The data an `RsAttrProcMacroOwner` or its stub keeps for proc macro expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcMacroStubbedText {
    pub stubbed_text: Option<String>,
    pub start_offset: TextSize,
    pub end_of_attrs_offset: TextSize,
}

/// An `RsAttrProcMacroOwner` as seen by `ProcMacroAttributeTest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrProcMacroOwnerInfo {
    /// `procMacroAttribute`.
    pub attribute: Option<ProcMacroAttributeKind>,
    /// `stubbedText`, `startOffset` and `endOfAttrsOffset` of the element.
    pub item: ProcMacroStubbedText,
    /// The same of a stub freshly created for the element, if it is an
    /// `RsAttrProcMacroOwnerStub`.
    pub stub: Option<ProcMacroStubbedText>,
}

/// The only `RsOuterAttributeOwner` of a file with attributes, `findItemWithAttrs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemWithAttrs {
    /// The element type, for messages.
    pub kind: String,
    /// `None` if the element is not an `RsAttrProcMacroOwner`.
    pub proc_macro_owner: Option<AttrProcMacroOwnerInfo>,
}

/// The `RunConfigurationProducer` asked for a configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunConfigurationProducerKind {
    /// `CargoExecutableRunConfigurationProducer`.
    Executable,
    /// `CargoTestRunConfigurationProducer`.
    Test,
    /// `CargoBenchRunConfigurationProducer`.
    Bench,
    /// `CompositeCargoRunConfigurationProducer`: the first of the others that applies.
    Composite,
}

/// What a run configuration is created for, IntelliJ's `ConfigurationContext`.
#[derive(Clone, Copy)]
pub enum RunConfigurationContext<'a> {
    /// The element at the caret of the editor.
    Caret(&'a Editor),
    /// A file or a directory, `ConfigurationContext.createEmptyContextForLocation`.
    Location(FileId),
}

/// The `ConfigurationContext` of `RunConfigurationProducerTestBase`.
#[derive(Clone, Copy)]
pub enum ProducerContext<'a> {
    /// The leaf element at `offset` (`checkOnLeaf`), or its innermost ancestor of the PSI class
    /// `ancestor` like `RsFunction` (`checkOnElement<T>`).
    Element {
        file: FileId,
        offset: TextSize,
        ancestor: Option<&'a str>,
    },
    /// Selected files and directories, `LangDataKeys.PSI_ELEMENT_ARRAY` (`checkOnFiles`), with
    /// the location at the caret of the editor.
    Files {
        editor: &'a Editor,
        files: &'a [VfsPath],
    },
}

/// The kind of text a process printed, IntelliJ's `ProcessOutputTypes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessTextKind {
    Stdout,
    Stderr,
    /// Text of the IDE itself, like the command line or the exit code.
    System,
}

/// What the console of a run received, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionEvent {
    /// Text the console shows as is.
    Text { text: String, kind: ProcessTextKind },
    /// Text the test events converter turned into the following test events.
    ConvertedText { text: String, kind: ProcessTextKind },
    /// A test event of a test run.
    TestEvent(ServiceMessageBuilder),
    /// The test framework started reporting tests, `onTestsReporterAttached`.
    TestsReporterAttached,
}

/// How running a configuration went, as seen by an `ExecutionListener`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionOutcome {
    /// `processNotStarted`, with the cause if there is one.
    NotStarted { cause: Option<String> },
    /// The process ran to its end.
    Terminated {
        /// Whether the run was shown in the test console, `SMTRunnerConsoleView`.
        test_console: bool,
        events: Vec<ExecutionEvent>,
        exit_code: i32,
    },
}

/// An event of the build tool window, `BuildProgressListener.onEvent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildViewEvent {
    /// `StartBuildEvent`.
    StartBuild {
        id: BuildEventId,
        message: String,
        build_title: String,
    },
    /// `FinishBuildEvent`.
    FinishBuild {
        id: BuildEventId,
        message: String,
        result: EventResult,
    },
    Event(BuildEvent),
}

/// A fold region of a console editor, `FoldRegion` of the `ConsoleViewImpl` editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleFold {
    pub placeholder: String,
    pub range: TextRange,
}

/// The state of a suggested change signature refactoring with the presentation of its signature
/// change, `SignatureChangePresentationModel`.
#[derive(Debug, Clone)]
pub struct SuggestedSignatureChange {
    pub error_level: ErrorLevel,
    pub old_signature: Signature,
    pub new_signature: Signature,
    pub old_presentation: Vec<TextFragment>,
    pub new_presentation: Vec<TextFragment>,
}

/// A postfix template of `RsPostfixTemplateProvider` as stored by `PostfixTemplateStorage`: a
/// user-defined `RsEditablePostfixTemplate`, possibly replacing a built-in template
/// (`PostfixChangedBuiltinTemplate`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostfixTemplateData {
    pub id: String,
    /// The key typed after the expression, with its leading dot, e.g. `.myKey`.
    pub key: String,
    /// The text of the live template, e.g. `($EXPR$ + $END$)`.
    pub template_text: String,
    pub example: String,
    pub conditions: Vec<RsPostfixTemplateExpressionCondition>,
    pub use_topmost_expression: bool,
    /// The id of the built-in template the template replaces.
    pub builtin_template_id: Option<String>,
    pub is_builtin: bool,
}

/// A TODO item of a file, IntelliJ's `TodoItem`: the range matched by its index pattern and the
/// ranges of the continuation lines of a multi-line TODO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoItem {
    pub range: TextRange,
    pub additional_ranges: Vec<TextRange>,
}

/// The parts of the engine the harness drives. All hooks default to
/// [`HookError::Unwired`].
pub trait TestEngineHooks: Send + Sync {
    /// Registers the engine services in a fresh fixture, after its Cargo project is set up.
    fn on_project_created(&self, _fixture: &TestFixture) {}

    /// Releases what [`TestEngineHooks::on_project_created`] set up, when the fixture is
    /// dropped at the end of the test.
    fn on_project_disposed(&self, _fixture: &TestFixture) {}

    /// `MacroExpansionManager.setMacroExpansionEnabled`.
    fn set_macro_expansion_enabled(&self, _db: &RoverDb, _enabled: bool) -> HookResult<()> {
        Err(HookError::Unwired("set_macro_expansion_enabled"))
    }

    /// `MacroExpansionManager.setUnitTestExpansionModeAndDirectory`.
    fn set_macro_expansion_scope(
        &self,
        _db: &RoverDb,
        _scope: MacroExpansionScope,
        _cache_key: &str,
    ) -> HookResult<()> {
        Err(HookError::Unwired("set_macro_expansion_scope"))
    }

    /// `MacroExpansionManager.updateInUnitTestMode`: expands macros and flushes the expansions
    /// into the database after files changed.
    fn update_macro_expansions(&self, _db: &RoverDb) -> HookResult<()> {
        Err(HookError::Unwired("update_macro_expansions"))
    }

    /// The expansion of the macro call at `offset`, `RsMacroExpansionTestBase`.
    fn expand_macro_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
    ) -> HookResult<String> {
        Err(HookError::Unwired("expand_macro_at"))
    }

    /// The ranges of the `RsPossibleMacroCall`s of a file that are macro calls, in preorder.
    fn macro_calls(&self, _db: &RoverDb, _file: FileId) -> HookResult<Vec<TextRange>> {
        Err(HookError::Unwired("macro_calls"))
    }

    /// `RsMacroExpansionTestBase.checkMacroExpansion`: the macro call at `range` expanded with
    /// `expandMacrosRecursively(replaceDollarCrate = false)`, the call itself by the
    /// function-like expander without the expansion cache (`expandMacroOrFail`). Fails if the
    /// call cannot be resolved or expanded.
    fn expand_macro_recursively(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _range: TextRange,
    ) -> HookResult<String> {
        Err(HookError::Unwired("expand_macro_recursively"))
    }

    /// `RsMacroExpansionTestBase.expandMacroAsTextWithErr` of the macro call at `range`: expands
    /// the call by the function-like expander without the expansion cache, giving the expansion
    /// error if it fails. Fails if the call cannot be resolved.
    fn expand_macro_with_err(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _range: TextRange,
    ) -> HookResult<Result<(), String>> {
        Err(HookError::Unwired("expand_macro_with_err"))
    }

    /// The only `RsOuterAttributeOwner` of the file, or the only one with raw meta items if
    /// there are several; fails if there is no such element.
    fn item_with_attrs(&self, _db: &RoverDb, _file: FileId) -> HookResult<ItemWithAttrs> {
        Err(HookError::Unwired("item_with_attrs"))
    }

    /// Resolves the reference element containing `offset`. With `follow_macro_expansions`,
    /// the element is looked up around the single token the token at `offset` expands to, if
    /// there is one, like `findElementsWithDataAndOffsetInEditor` with `followMacroExpansions`.
    fn resolve_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _follow_macro_expansions: bool,
    ) -> HookResult<ResolveOutcome> {
        Err(HookError::Unwired("resolve_at"))
    }

    /// `findElementInEditor<RsReferenceElement>()` followed by `reference.multiResolve()` and
    /// `reference.isReferenceTo` of each variant; `None` if no reference element contains
    /// `offset`. `follow_macro_expansions` is as in [`TestEngineHooks::resolve_at`].
    fn multi_resolve_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _follow_macro_expansions: bool,
    ) -> HookResult<Option<MultiResolvedReference>> {
        Err(HookError::Unwired("multi_resolve_at"))
    }

    /// `findElementInFile<T>()` followed by `reference.resolve()`: the innermost element of the
    /// PSI class `psi_class` (e.g. `RsPath` or `RsMethodCall`) containing `offset`, if any.
    /// `follow_macro_expansions` is as in [`TestEngineHooks::resolve_at`].
    fn resolve_reference_of(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _psi_class: &str,
        _follow_macro_expansions: bool,
    ) -> HookResult<Option<ReferenceElement>> {
        Err(HookError::Unwired("resolve_reference_of"))
    }

    /// `myFixture.findUsages(element)` for the named element whose name is at `offset`
    /// (`findTargetElement(ELEMENT_NAME_ACCEPTED)`). `dialog` answers the yes/no dialogs
    /// (`withTestDialog(OK/NO)`); without an answer showing a dialog fails.
    fn find_usages(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _dialog: Option<bool>,
    ) -> HookResult<Vec<FoundUsage>> {
        Err(HookError::Unwired("find_usages"))
    }

    /// The usage view of `myFixture.getUsageViewTreeTextRepresentation(element)` for the
    /// innermost `RsNamedElement` containing `offset` (`findElementInEditor<RsNamedElement>`).
    /// `follow_macro_expansions` is as in [`TestEngineHooks::resolve_at`], `dialog` as in
    /// [`TestEngineHooks::find_usages`].
    fn usage_view(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _follow_macro_expansions: bool,
        _dialog: Option<bool>,
    ) -> HookResult<UsageViewContent> {
        Err(HookError::Unwired("usage_view"))
    }

    /// Excludes the directory `path` from the indices, like adding an exclude folder to the
    /// content entry of the module.
    fn exclude_from_index(&self, _db: &RoverDb, _path: &VfsPath) -> HookResult<()> {
        Err(HookError::Unwired("exclude_from_index"))
    }

    /// `elementType.shouldCreateStub(node)`: whether the stub builder creates a stub for
    /// `node`; `false` for elements that are not stub based.
    fn should_create_stub(&self, _node: &SyntaxNode) -> HookResult<bool> {
        Err(HookError::Unwired("should_create_stub"))
    }

    /// `RsFileStub.Type.builder.skipChildProcessingWhenBuildingStubs(parent, node)`.
    fn skip_child_processing_when_building_stubs(
        &self,
        _parent: &SyntaxNode,
        _node: &SyntaxNode,
    ) -> HookResult<bool> {
        Err(HookError::Unwired(
            "skip_child_processing_when_building_stubs",
        ))
    }

    /// `(file.findReferenceAt(offset) as? WebReference)?.url`: the URL of the only reference
    /// containing `offset` if it is a web reference; `None` when there is no reference there,
    /// it is not a web reference, or several references contain `offset`.
    fn web_reference_url_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
    ) -> HookResult<Option<String>> {
        Err(HookError::Unwired("web_reference_url_at"))
    }

    /// The innermost `RsNamedElement` containing `offset`, the `//X` target of resolve tests.
    /// `follow_macro_expansions` is as in [`TestEngineHooks::resolve_at`].
    fn named_element_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _follow_macro_expansions: bool,
    ) -> HookResult<Option<NodeKey>> {
        Err(HookError::Unwired("named_element_at"))
    }

    /// The innermost element of the PSI class `psi_class` (e.g. `RsImplItem` or `RsFieldDecl`)
    /// containing `offset`, the `//X` target of `checkByCodeGeneric<T>`.
    /// `follow_macro_expansions` is as in [`TestEngineHooks::resolve_at`].
    fn element_of_class_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _psi_class: &str,
        _follow_macro_expansions: bool,
    ) -> HookResult<Option<NodeKey>> {
        Err(HookError::Unwired("element_of_class_at"))
    }

    /// The type of the innermost expression containing `offset`, rendered with
    /// `skipUnchangedDefaultGenericArguments = false` and `useAliasNames = false`; `None` if
    /// there is no expression. `follow_macro_expansions` is as in
    /// [`TestEngineHooks::resolve_at`].
    fn expr_type_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _follow_macro_expansions: bool,
    ) -> HookResult<Option<String>> {
        Err(HookError::Unwired("expr_type_at"))
    }

    /// `RsExpr.type.shortPresentableText` of the innermost expression containing `offset`;
    /// `None` if there is no expression.
    fn expr_short_type_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
    ) -> HookResult<Option<String>> {
        Err(HookError::Unwired("expr_short_type_at"))
    }

    /// The types of the innermost type reference containing `offset` (`rawType`, or
    /// `normType` with `normalize`) rendered in `mode`; `None` if there is no type reference.
    fn type_reference_types_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _normalize: bool,
        _mode: TypeRenderMode,
    ) -> HookResult<Option<TypeReferenceTypes>> {
        Err(HookError::Unwired("type_reference_types_at"))
    }

    /// Whether the `rawType` of the innermost type reference containing `offset` needs drop,
    /// `ImplLookup.relativeTo(typeRef).needsDrop(typeRef.rawType, typeRef)`; `None` if there is
    /// no type reference.
    fn type_reference_needs_drop_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
    ) -> HookResult<Option<ThreeValuedLogic>> {
        Err(HookError::Unwired("type_reference_needs_drop_at"))
    }

    /// The region of the first trait object (in `walk` order) in the `rawType` of the innermost
    /// type reference containing `offset`, rendered like `Region.toString()`. `None` if there is
    /// no type reference; `Some(None)` if its type contains no trait object.
    fn type_reference_trait_object_region_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
    ) -> HookResult<Option<Option<String>>> {
        Err(HookError::Unwired("type_reference_trait_object_region_at"))
    }

    /// The adjustments of the innermost `element` containing `offset`; `None` if there is no
    /// such element.
    fn adjustments_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _element: AdjustedElement,
    ) -> HookResult<Option<Vec<AdjustmentInfo>>> {
        Err(HookError::Unwired("adjustments_at"))
    }

    /// The memory categorization (`RsExpr.cmt`) of the innermost expression containing
    /// `offset`: `None` if there is no expression, `Some(None)` if the expression has no
    /// categorization.
    fn expr_cmt_at(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
    ) -> HookResult<Option<Option<CmtInfo>>> {
        Err(HookError::Unwired("expr_cmt_at"))
    }

    /// The innermost path expression containing `offset` with the liveness of the function
    /// containing it (`ancestorStrict<RsFunction>()!!.liveness`); `None` if there is no path
    /// expression.
    fn liveness_at_path_expr(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
    ) -> HookResult<Option<LivenessAtPathExpr>> {
        Err(HookError::Unwired("liveness_at_path_expr"))
    }

    /// The functions declared at the top level of a file, each with the timestamp of its
    /// inference result (`selfInferenceResult.getTimestamp()`), which changes when the types
    /// of the function are inferred again.
    fn inference_timestamps(
        &self,
        _db: &RoverDb,
        _file: FileId,
    ) -> HookResult<Vec<(String, std::time::Instant)>> {
        Err(HookError::Unwired("inference_timestamps"))
    }

    /// The timestamp of the def map of the crate of a file (`defMap.timestamp`), updating the
    /// def map first if needed; it changes when the def map is rebuilt.
    fn def_map_timestamp(&self, _db: &RoverDb, _file: FileId) -> HookResult<i64> {
        Err(HookError::Unwired("def_map_timestamp"))
    }

    /// The error-severity type inference diagnostics of a file, one line each.
    fn inference_errors(&self, _db: &RoverDb, _file: FileId) -> HookResult<Vec<String>> {
        Err(HookError::Unwired("inference_errors"))
    }

    /// The control flow graph of the body of the first function of a file in the DOT language
    /// (`ControlFlowGraph.buildFor(...).graph.createDotDescription()`); `None` if the file has
    /// no function.
    fn control_flow_graph_dot(&self, _db: &RoverDb, _file: FileId) -> HookResult<Option<String>> {
        Err(HookError::Unwired("control_flow_graph_dot"))
    }

    /// The kinds (`FragmentKind` names like `Expr`) of the fragments `MacroGraphWalker` finds
    /// in the argument of the only macro call of a file, walking the graph of the macro it
    /// resolves to up to the end of the leaf before `caret`.
    fn macro_graph_walker_fragment_kinds(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _caret: TextSize,
    ) -> HookResult<Vec<String>> {
        Err(HookError::Unwired("macro_graph_walker_fragment_kinds"))
    }

    /// The depth-first traversal trace (`MacroGraph.depthFirstTraversalTrace()`) of the graph
    /// of the only macro definition of a file.
    fn macro_graph_trace(&self, _db: &RoverDb, _file: FileId) -> HookResult<String> {
        Err(HookError::Unwired("macro_graph_trace"))
    }

    /// Expressions of a file (including macro expansions) left without an inferred type.
    fn untypified_expressions(&self, _db: &RoverDb, _file: FileId) -> HookResult<Vec<String>> {
        Err(HookError::Unwired("untypified_expressions"))
    }

    /// Runs annotators and inspections on a file.
    fn highlight(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _request: &HighlightRequest,
    ) -> HookResult<Vec<Annotation>> {
        Err(HookError::Unwired("highlight"))
    }

    /// The highlights of the rainbow visitors on a file, with a rainbow highlighter of
    /// `colors_count` colors.
    fn rainbow_highlighting(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _colors_count: usize,
    ) -> HookResult<Vec<RainbowHighlight>> {
        Err(HookError::Unwired("rainbow_highlighting"))
    }

    /// The host ranges of the fragments of a file other languages (e.g. doctests) are injected
    /// into, highlighted by `InjectedGeneralHighlightingPass` as `INJECTED_LANGUAGE_FRAGMENT`.
    fn injected_fragments(&self, _db: &RoverDb, _file: FileId) -> HookResult<Vec<TextRange>> {
        Err(HookError::Unwired("injected_fragments"))
    }

    /// Runs annotators and inspections on a code fragment with the text `text`, made by the
    /// Kotlin constructor `constructor` (e.g. `RsExpressionCodeFragment`) in the context of the
    /// element at `offset` of `file`; the ranges are offsets in `text`.
    fn highlight_code_fragment(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _constructor: &str,
        _text: &str,
        _request: &HighlightRequest,
    ) -> HookResult<Vec<Annotation>> {
        Err(HookError::Unwired("highlight_code_fragment"))
    }

    /// The names of the quick fixes and intentions available at the caret.
    fn available_intentions(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _request: &HighlightRequest,
    ) -> HookResult<Vec<String>> {
        Err(HookError::Unwired("available_intentions"))
    }

    /// Applies the quick fix or intention named `name` at the caret, editing `editor`. Returns
    /// the preview text when the action supports previews.
    fn apply_intention(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _request: &HighlightRequest,
        _name: &str,
    ) -> HookResult<Option<String>> {
        Err(HookError::Unwired("apply_intention"))
    }

    /// `CodeInsightTestFixtureImpl.instantiateAndRun(file, editor, [], canChangeDocument =
    /// true)`: highlights the file of `editor`, then lets `ShowAutoImportPass` import the only
    /// candidates of the unresolved references with quick fixes away from the caret when
    /// `RsCodeInsightSettings.addUnambiguousImportsOnTheFly` is on.
    fn highlight_allowing_modifications(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _request: &HighlightRequest,
    ) -> HookResult<()> {
        Err(HookError::Unwired("highlight_allowing_modifications"))
    }

    /// Whether the intention `intention` (class name) is available at the caret.
    fn is_intention_available(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _intention: &str,
    ) -> HookResult<bool> {
        Err(HookError::Unwired("is_intention_available"))
    }

    /// Invokes the intention `intention` (class name) at the caret, editing `editor`. Returns
    /// the preview text when the intention supports previews.
    fn invoke_intention(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _intention: &str,
    ) -> HookResult<Option<String>> {
        Err(HookError::Unwired("invoke_intention"))
    }

    /// Sets the text of the argument `AddFmtStringArgumentIntention` adds
    /// (`AddFmtStringArgumentIntention.CODE_FRAGMENT_TEXT`).
    fn set_add_fmt_string_argument_text(&self, _text: &str) -> HookResult<()> {
        Err(HookError::Unwired("set_add_fmt_string_argument_text"))
    }

    /// Basic completion at the caret, `invocation_count` times. With `auto_insert_single`
    /// (`AUTOCOMPLETE_ON_CODE_COMPLETION`) a single variant is inserted right away.
    fn complete(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _invocation_count: u32,
        _auto_insert_single: bool,
    ) -> HookResult<CompletionOutcome> {
        Err(HookError::Unwired("complete"))
    }

    /// Selects the lookup item `lookup_string` of the last completion, finishing with
    /// `completion_char`.
    fn select_completion(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _lookup_string: &str,
        _completion_char: char,
    ) -> HookResult<()> {
        Err(HookError::Unwired("select_completion"))
    }

    /// [`TestEngineHooks::complete`] in the input of a Rust console: the text of `editor` is an
    /// `RsReplCodeFragment` whose context holds `previous_commands`, the commands the console
    /// executed before (`RsConsoleCodeFragmentContext.updateContext`).
    fn complete_in_console(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _previous_commands: &[String],
        _invocation_count: u32,
        _auto_insert_single: bool,
    ) -> HookResult<CompletionOutcome> {
        Err(HookError::Unwired("complete_in_console"))
    }

    /// [`TestEngineHooks::complete`] in a code fragment: the text of `editor` is the text of a
    /// fragment made by the Kotlin constructor `constructor` (e.g. `RsExpressionCodeFragment`)
    /// in the context of the element at `offset` of `file`.
    #[allow(clippy::too_many_arguments)]
    fn complete_in_code_fragment(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _file: FileId,
        _offset: TextSize,
        _constructor: &str,
        _invocation_count: u32,
        _auto_insert_single: bool,
    ) -> HookResult<CompletionOutcome> {
        Err(HookError::Unwired("complete_in_code_fragment"))
    }

    /// [`TestEngineHooks::select_completion`] in the input of a Rust console, see
    /// [`TestEngineHooks::complete_in_console`].
    fn select_completion_in_console(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _previous_commands: &[String],
        _lookup_string: &str,
        _completion_char: char,
    ) -> HookResult<()> {
        Err(HookError::Unwired("select_completion_in_console"))
    }

    /// Reformats the file of `editor`, or `range` of it.
    fn reformat(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _range: Option<TextRange>,
    ) -> HookResult<()> {
        Err(HookError::Unwired("reformat"))
    }

    /// `FileDocumentManagerListener.beforeDocumentSaving`: runs the listeners of the engine
    /// (`RustfmtWatcher`) right before the unsaved text of `file` is written to disk. They may
    /// change the text, committing it to `db`.
    fn before_document_saving(&self, _db: &RoverDb, _file: FileId) -> HookResult<()> {
        Err(HookError::Unwired("before_document_saving"))
    }

    /// Sets the `LINE_COMMENT_ADD_SPACE` option of the Rust common code style settings of the
    /// project, which the commenter reads.
    fn set_line_comment_add_space(&self, _db: &RoverDb, _enabled: bool) -> HookResult<()> {
        Err(HookError::Unwired("set_line_comment_add_space"))
    }

    /// Types `text` at the caret through the typed and enter handlers.
    fn type_text(&self, _db: &RoverDb, _editor: &mut Editor, _text: &str) -> HookResult<()> {
        Err(HookError::Unwired("type_text"))
    }

    /// Types `text` char by char with the completion auto popup enabled, like
    /// `CompletionAutoPopupTester.typeWithPauses`; returns whether a completion lookup is shown
    /// afterwards.
    fn type_with_auto_popup(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _text: &str,
    ) -> HookResult<bool> {
        Err(HookError::Unwired("type_with_auto_popup"))
    }

    /// `BraceMatchingUtil.getMatchedBraceOffset(editor, forward, file)`: the offset of the brace
    /// matching the brace at the caret, `None` if it has no match.
    fn matched_brace_offset(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _forward: bool,
    ) -> HookResult<Option<TextSize>> {
        Err(HookError::Unwired("matched_brace_offset"))
    }

    /// Whether the editor action `action_id` is enabled at the caret, the presentation
    /// `myFixture.testAction(action)` returns.
    fn is_editor_action_enabled(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _action_id: &str,
    ) -> HookResult<bool> {
        Err(HookError::Unwired("is_editor_action_enabled"))
    }

    /// Performs an editor action by its IntelliJ id, e.g. `EditorJoinLines`,
    /// `MoveStatementUp`, `CommentByLineComment`.
    fn perform_editor_action(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _action_id: &str,
    ) -> HookResult<()> {
        Err(HookError::Unwired("perform_editor_action"))
    }

    /// Performs `EditorCopy`: the clipboard contents for the selection (or the line at the
    /// caret), with the data the copy-paste post-processors collected.
    fn copy(&self, _db: &RoverDb, _editor: &mut Editor) -> HookResult<Transferable> {
        Err(HookError::Unwired("copy"))
    }

    /// Performs `EditorPaste` with `contents` in the clipboard, running the copy-paste
    /// post-processors on the pasted text.
    fn paste(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _contents: &Transferable,
    ) -> HookResult<()> {
        Err(HookError::Unwired("paste"))
    }

    /// Whether the postfix template of class `template_class` (with the presentable name
    /// `template_name`, if given) applies at the caret, `PostfixLiveTemplate.isApplicableTemplate`
    /// with the key of the template.
    fn is_postfix_template_applicable(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _template_class: &str,
        _template_name: Option<&str>,
    ) -> HookResult<bool> {
        Err(HookError::Unwired("is_postfix_template_applicable"))
    }

    /// The surround templates applicable to the selection, by description.
    fn surrounders(&self, _db: &RoverDb, _editor: &Editor) -> HookResult<Vec<String>> {
        Err(HookError::Unwired("surrounders"))
    }

    /// Surrounds the selection with the surrounder described as `surrounder`.
    fn surround_with(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _surrounder: &str,
    ) -> HookResult<()> {
        Err(HookError::Unwired("surround_with"))
    }

    /// Runs a refactoring at the caret.
    fn refactor(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _request: &RefactoringRequest,
    ) -> HookResult<()> {
        Err(HookError::Unwired("refactor"))
    }

    /// The text of the "Suggested Refactoring" intention available at the caret of `editor`
    /// (`SuggestedRefactoringIntentionContributor`), `None` if there is none. `history` holds
    /// the texts of the document before each of the edits made since it was opened, the
    /// oldest first; the edits are the changes the suggested refactoring provider tracks.
    fn suggested_refactoring(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _history: &[String],
    ) -> HookResult<Option<String>> {
        Err(HookError::Unwired("suggested_refactoring"))
    }

    /// The signature change of the suggested change signature refactoring after the edits of
    /// [`TestEngineHooks::suggested_refactoring`], its state refined with resolve
    /// (`refineSignaturesWithResolve`).
    fn suggested_signature_change(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _history: &[String],
    ) -> HookResult<SuggestedSignatureChange> {
        Err(HookError::Unwired("suggested_signature_change"))
    }

    /// Invokes the "Suggested Refactoring" intention after the edits of
    /// [`TestEngineHooks::suggested_refactoring`], then performs the postponed formatting.
    /// `new_parameter_values` are the expressions given to the parameters added by a change
    /// signature (`_suggestedChangeSignatureNewParameterValuesForTests`), by index; without
    /// them the new parameters get no value.
    fn perform_suggested_refactoring(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _history: &[String],
        _new_parameter_values: Option<&[String]>,
    ) -> HookResult<()> {
        Err(HookError::Unwired("perform_suggested_refactoring"))
    }

    /// Saves `template` with the templates of `RsPostfixTemplateProvider` in a
    /// `PostfixTemplateStorage`, loads that state into the storage of the application and
    /// returns the first template it has for the provider.
    fn reload_postfix_template(
        &self,
        _template: &PostfixTemplateData,
    ) -> HookResult<PostfixTemplateData> {
        Err(HookError::Unwired("reload_postfix_template"))
    }

    /// Makes `templates` the custom templates of `RsPostfixTemplateProvider` in the storage of
    /// the application, `PostfixTemplateStorage.getInstance().setTemplates(provider, templates)`.
    fn set_custom_postfix_templates(
        &self,
        _db: &RoverDb,
        _templates: &[PostfixTemplateData],
    ) -> HookResult<()> {
        Err(HookError::Unwired("set_custom_postfix_templates"))
    }

    /// Whether the template of `RsPostfixTemplateProvider` with the key `key` (with its leading
    /// dot) applies at the caret of `editor`,
    /// `PostfixLiveTemplate.isApplicableTemplate(provider, key, file, editor)`.
    fn is_custom_postfix_template_applicable(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _key: &str,
    ) -> HookResult<bool> {
        Err(HookError::Unwired("is_custom_postfix_template_applicable"))
    }

    fn line_markers(&self, _db: &RoverDb, _file: FileId) -> HookResult<Vec<LineMarkerInfo>> {
        Err(HookError::Unwired("line_markers"))
    }

    /// The anchor ranges of the line separators `RsMethodLineSeparatorProvider` contributes to
    /// the markers of [`TestEngineHooks::line_markers`] with `SHOW_METHOD_SEPARATORS` set to
    /// `show_method_separators`; such markers have no tooltip.
    fn method_line_separators(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _show_method_separators: bool,
    ) -> HookResult<Vec<TextRange>> {
        Err(HookError::Unwired("method_line_separators"))
    }

    /// For each marker of [`TestEngineHooks::line_markers`], in the same order, the URL that
    /// invoking its navigation handler opens in the browser, `None` if it opens none.
    fn line_marker_browser_urls(
        &self,
        _db: &RoverDb,
        _file: FileId,
    ) -> HookResult<Vec<Option<String>>> {
        Err(HookError::Unwired("line_marker_browser_urls"))
    }

    /// Invokes the navigation handler of the marker at `index` of
    /// [`TestEngineHooks::line_markers`] on the element the marker is anchored at,
    /// `LineMarkerInfo.invokeNavigationHandler(element)`. Fails if the marker has no handler.
    fn invoke_line_marker_navigation_handler(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _index: usize,
    ) -> HookResult<()> {
        Err(HookError::Unwired("invoke_line_marker_navigation_handler"))
    }

    /// Invokes the navigation handler of the implementations marker at `index` of
    /// [`TestEngineHooks::line_markers`] in unit test mode,
    /// `LineMarkerInfo.invokeNavigationHandler(element, RsImplsLineMarkerProvider.RENDERED_IMPLS)`:
    /// the texts of the implementations the popup lists, in its order.
    fn line_marker_rendered_impls(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _index: usize,
    ) -> HookResult<Vec<String>> {
        Err(HookError::Unwired("line_marker_rendered_impls"))
    }

    /// The inlay hints of a file rendered like IntelliJ's `LinearOrderInlayRenderer.toString()`,
    /// e.g. `[:  i32]`.
    fn inlay_hints(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _kind: InlayHintKind,
    ) -> HookResult<Vec<HintMarker>> {
        Err(HookError::Unwired("inlay_hints"))
    }

    /// The hints of `RsChainMethodTypeHintsProvider`, rendered like [`TestEngineHooks::inlay_hints`],
    /// with its `showSameConsecutiveTypes` setting set to `show_same_consecutive_types`.
    fn chain_method_hints(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _show_same_consecutive_types: bool,
    ) -> HookResult<Vec<HintMarker>> {
        Err(HookError::Unwired("chain_method_hints"))
    }

    /// The parameter name hints of a file, the way `ParameterHintsPass` collects them from the
    /// `InlayParameterHintsProvider`. `smart` is the value of the provider's smart hints option.
    fn parameter_hints(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _smart: bool,
    ) -> HookResult<Vec<HintMarker>> {
        Err(HookError::Unwired("parameter_hints"))
    }

    /// The entries of the code vision providers of a file, provider after provider in the order
    /// of the `CodeVisionHost` and in document order for each provider, the way the daemon's
    /// code vision pass computes them. `slow_usages` is the `org.rust.code.vision.usage.slow`
    /// registry value.
    fn code_vision(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _slow_usages: bool,
    ) -> HookResult<Vec<CodeVisionLens>> {
        Err(HookError::Unwired("code_vision"))
    }

    /// The entries of `VcsCodeVisionProvider` for a file in document order after
    /// `preparePreview`, which gives every element the language's `VcsCodeVisionLanguageContext`
    /// accepts the preview author info `John Smith` with two other authors.
    fn vcs_code_vision(&self, _db: &RoverDb, _file: FileId) -> HookResult<Vec<CodeVisionLens>> {
        Err(HookError::Unwired("vcs_code_vision"))
    }

    fn folding_regions(&self, _db: &RoverDb, _file: FileId) -> HookResult<Vec<FoldingDescriptor>> {
        Err(HookError::Unwired("folding_regions"))
    }

    /// The fold regions of the editor of a Rust console (`RsConsoleView`) after `text` is
    /// printed as normal output and flushed, in document order.
    fn console_folds(&self, _db: &RoverDb, _text: &str) -> HookResult<Vec<ConsoleFold>> {
        Err(HookError::Unwired("console_folds"))
    }

    /// The children of the structure view root of a file.
    fn structure_view(
        &self,
        _db: &RoverDb,
        _file: FileId,
    ) -> HookResult<Vec<StructureViewElement>> {
        Err(HookError::Unwired("structure_view"))
    }

    /// The ranges `HighlightUsagesHandler.invoke` highlights for the caret (or selection) of
    /// `editor`, one per highlighter of the markup model.
    fn highlight_usages(&self, _db: &RoverDb, _editor: &Editor) -> HookResult<Vec<TextRange>> {
        Err(HookError::Unwired("highlight_usages"))
    }

    /// The TODO items the highlighting pass shows for a file,
    /// `PsiTodoSearchHelper.findTodoItemsLight` over the whole file with the TODO patterns of
    /// the project and multi-line TODOs enabled.
    fn todo_items(&self, _db: &RoverDb, _file: FileId) -> HookResult<Vec<TodoItem>> {
        Err(HookError::Unwired("todo_items"))
    }

    /// The quick documentation of the element at the caret, as HTML.
    fn documentation(&self, _db: &RoverDb, _editor: &Editor) -> HookResult<Option<String>> {
        Err(HookError::Unwired("documentation"))
    }

    /// `RsDocumentationProvider.generateRenderedDoc` of every doc comment among the `docElements()`
    /// of the documentation target at the caret, joined with newlines. `None` if the target is not
    /// an `RsDocAndAttributeOwner`.
    fn rendered_documentation(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
    ) -> HookResult<Option<String>> {
        Err(HookError::Unwired("rendered_documentation"))
    }

    /// `RsDocumentationProvider.getDocumentationElementForLink(link, context)` with the innermost
    /// `RsNamedElement` containing `offset` as the context: the named element the documentation
    /// link `link` refers to, if any. `follow_macro_expansions` is as in
    /// [`TestEngineHooks::resolve_at`].
    fn documentation_element_for_link(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _link: &str,
        _follow_macro_expansions: bool,
    ) -> HookResult<Option<NodeKey>> {
        Err(HookError::Unwired("documentation_element_for_link"))
    }

    /// `RsDocumentationProvider.getDocumentationElementForLink(link, context)` with the element
    /// `context` at `offset` as the context: the path of the file containing the element the
    /// link refers to (`containingFile.virtualFile`), `None` if the link doesn't resolve.
    /// `follow_macro_expansions` is as in [`TestEngineHooks::resolve_at`].
    fn documentation_link_target_file(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _offset: TextSize,
        _context: DocLinkContext,
        _link: &str,
        _follow_macro_expansions: bool,
    ) -> HookResult<Option<VfsPath>> {
        Err(HookError::Unwired("documentation_link_target_file"))
    }

    /// The parameter info `handler` shows at the caret: `findElementForParameterInfo` with its
    /// items rendered by `updateUI`, and the current parameter of
    /// `findElementForUpdatingParameterInfo` and `updateParameterInfo`. `None` if the handler
    /// finds no element.
    fn parameter_info(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _handler: ParameterInfoHandlerKind,
    ) -> HookResult<Option<ParameterInfo>> {
        Err(HookError::Unwired("parameter_info"))
    }

    /// The quick navigation info (ctrl+hover) of the element at the caret.
    fn quick_navigation_info(&self, _db: &RoverDb, _editor: &Editor) -> HookResult<Option<String>> {
        Err(HookError::Unwired("quick_navigation_info"))
    }

    /// `ShowImplementationsAction` at the caret: the text the implementation view shows for its
    /// first element, `None` if it shows no elements.
    fn implementation_view_text(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
    ) -> HookResult<Option<String>> {
        Err(HookError::Unwired("implementation_view_text"))
    }

    /// `CodeInsightTestUtil.gotoImplementation` at the caret: the targets `GotoImplementationHandler`
    /// finds once its background search completes, each rendered like
    /// `GotoTargetHandler.GotoData.getComparingObject` as its presentable, container and
    /// location texts joined by spaces.
    fn goto_implementation_targets(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
    ) -> HookResult<Vec<String>> {
        Err(HookError::Unwired("goto_implementation_targets"))
    }

    /// `RsDocumentationProvider.getUrlFor` of the documentation target at the caret: the URLs
    /// of its external documentation.
    fn documentation_urls(&self, _db: &RoverDb, _editor: &Editor) -> HookResult<Vec<String>> {
        Err(HookError::Unwired("documentation_urls"))
    }

    /// The MIR of function `fn_name` printed like `MirPrettyPrinter`.
    fn mir_dump(&self, _db: &RoverDb, _file: FileId, _fn_name: &str) -> HookResult<String> {
        Err(HookError::Unwired("mir_dump"))
    }

    /// The MIR of function `fn_name` printed like `MirPrettyPrinter`, annotated with the
    /// fixpoint of `analysis` like `MirDataflowTestBase`: the state on entry to and exit from
    /// each block, and the state changes of each statement and terminator.
    fn mir_dataflow_dump(
        &self,
        _db: &RoverDb,
        _file: FileId,
        _fn_name: &str,
        _analysis: MirDataflowAnalysis,
    ) -> HookResult<String> {
        Err(HookError::Unwired("mir_dataflow_dump"))
    }

    /// The run configurations produced for the context at the caret (or for the selected
    /// files), serialized like `RunConfigurationProducerTestBase.checkOnFiles`.
    fn run_configurations(&self, _db: &RoverDb, _editor: &Editor) -> HookResult<String> {
        Err(HookError::Unwired("run_configurations"))
    }

    /// The run configurations produced for `context` (`configurationsFromContext`) after the
    /// template of `CargoCommandConfiguration` got the Kotlin property values of `template`
    /// (e.g. `{"channel": "NIGHTLY", "env": {"envs": {"FOO": "BAR"}, "passParentEnvs": true}}`),
    /// serialized like `RunConfigurationProducerTestBase.check`.
    fn run_configurations_for(
        &self,
        _db: &RoverDb,
        _context: ProducerContext<'_>,
        _template: &serde_json::Value,
    ) -> HookResult<String> {
        Err(HookError::Unwired("run_configurations_for"))
    }

    /// Whether `configuration` is one `producer` creates for `context`,
    /// `RunConfigurationProducer.isConfigurationFromContext`.
    fn is_configuration_from_context(
        &self,
        _db: &RoverDb,
        _configuration: &CargoCommandConfiguration,
        _context: RunConfigurationContext<'_>,
        _producer: RunConfigurationProducerKind,
    ) -> HookResult<bool> {
        Err(HookError::Unwired("is_configuration_from_context"))
    }

    /// The configuration `producer` creates for `context`,
    /// `RunConfigurationProducer.createConfigurationFromContext`.
    fn run_configuration_from_context(
        &self,
        _db: &RoverDb,
        _context: RunConfigurationContext<'_>,
        _producer: RunConfigurationProducerKind,
    ) -> HookResult<Option<CargoCommandConfiguration>> {
        Err(HookError::Unwired("run_configuration_from_context"))
    }

    /// Runs a configuration with the default executor and waits for the process to end.
    fn execute_run_configuration(
        &self,
        _db: &RoverDb,
        _configuration: &CargoCommandConfiguration,
    ) -> HookResult<ExecutionOutcome> {
        Err(HookError::Unwired("execute_run_configuration"))
    }

    /// Builds a build configuration (`cargo build`, `check`...) with `CargoBuildManager.build`,
    /// reporting its progress to `indicator` and the build tool window events to `listener`.
    fn build(
        &self,
        _db: &RoverDb,
        _configuration: &CargoCommandConfiguration,
        _indicator: Arc<dyn BuildProgress>,
        _listener: &mut dyn FnMut(BuildViewEvent),
    ) -> HookResult<CargoBuildResult> {
        Err(HookError::Unwired("build"))
    }

    /// `RsBuildAction.performForContext`: with the build tool window, `CargoBuildTaskRunner`
    /// building the module with `CargoBuildManager.build`, either the build configuration of
    /// `selected_configuration` (`RunManager.selectedConfiguration`) or all Cargo projects.
    /// Returns `CargoBuildManager.lastBuildCommandLine`, the command line of the last build
    /// started, if any.
    fn perform_build_action(
        &self,
        _db: &RoverDb,
        _selected_configuration: Option<&CargoCommandConfiguration>,
        _indicator: Arc<dyn BuildProgress>,
        _listener: &mut dyn FnMut(BuildViewEvent),
    ) -> HookResult<Option<CargoCommandLine>> {
        Err(HookError::Unwired("perform_build_action"))
    }

    /// Where the test tree node with the location URL `url` (`cargo:test://...`) navigates
    /// to, `SMTestProxy.getLocation(...).openFileDescriptor`.
    fn test_location(&self, _db: &RoverDb, _url: &str) -> HookResult<Option<(FileId, TextSize)>> {
        Err(HookError::Unwired("test_location"))
    }

    /// The testmark of a Kotlin testmark object, e.g. `TypeInferenceMarks.MethodPickDerefOrder`.
    fn testmark(&self, _name: &str) -> Option<&'static Testmark> {
        None
    }
}

/// The hooks used before the engine is wired: every engine operation is unavailable.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwiredEngine;

impl TestEngineHooks for UnwiredEngine {}

static ENGINE_HOOKS: RwLock<Option<Arc<dyn TestEngineHooks>>> = RwLock::new(None);

/// Installs the hooks used by fixtures created afterwards.
pub fn set_engine_hooks(hooks: Arc<dyn TestEngineHooks>) {
    *ENGINE_HOOKS.write().unwrap_or_else(|it| it.into_inner()) = Some(hooks);
}

/// The installed hooks, [`UnwiredEngine`] by default.
pub fn engine_hooks() -> Arc<dyn TestEngineHooks> {
    ENGINE_HOOKS
        .read()
        .unwrap_or_else(|it| it.into_inner())
        .clone()
        .unwrap_or_else(|| Arc::new(UnwiredEngine))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::panic_message;

    #[test]
    fn unwired_hooks_panic_with_hook_error() {
        let db = RoverDb::new();
        let result = UnwiredEngine.resolve_at(&db, FileId(0), TextSize::from(0), false);
        assert_eq!(result, Err(HookError::Unwired("resolve_at")));
        let payload = std::panic::catch_unwind(|| expect_hook(result)).unwrap_err();
        assert_eq!(
            payload.downcast_ref::<HookError>(),
            Some(&HookError::Unwired("resolve_at"))
        );
        let payload =
            std::panic::catch_unwind(|| expect_hook::<()>(Err(HookError::Failed("x".into()))))
                .unwrap_err();
        assert_eq!(panic_message(payload.as_ref()), "x");
    }
}
