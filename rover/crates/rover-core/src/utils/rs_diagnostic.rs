//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/RsDiagnostic.kt
//!
//! Diagnostics produced by the semantic engine, as pure data.
//!
//! The engine reports an [`RsDiagnostic`] with [`FixDescriptor`]s describing the quick fixes;
//! the IDE layer turns them into annotations and attaches the concrete quick fixes.

use std::any::Any;
use std::fmt;
use std::sync::{Arc, LazyLock};

use indexmap::{IndexMap, IndexSet};
use rover_base::bundle::RsBundle;
use rover_base::colors::RsColor;
use rover_base::text::TextRange;
use rover_cargo::toolchain::impl_::rustc_version::RustcVersion;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsBlockExpr, RsCallExpr, RsCastExpr, RsConstant, RsContExpr, RsEnumVariant,
    RsExpr, RsFunction, RsImplItem, RsLifetime, RsLitExpr, RsMatchExpr, RsMetaItem, RsModDeclItem,
    RsPat, RsPatBinding, RsPatField, RsPatTupleStruct, RsPolybound, RsSelfParameter,
    RsStructLiteralField, RsTraitItem, RsTraitRef, RsTraitType, RsTypeReference,
    RsValueParameterList, RsVis, RsVisRestriction,
};
use rover_syntax::ptr::NodeKey;
use rustc_hash::FxBuildHasher;
use smol_str::SmolStr;

use crate::check_match::pattern::Pattern;
use crate::lang_core::compiler_feature::CompilerFeature;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, PsiElement, PsiNode, RsElement, RsFileNode, RsNode,
};
use crate::psi::ext::AnyRsQualifiedNamedElement;
use crate::resolve::scope_entry::Namespace;
use crate::resolve::{ImplLookup, KnownItems};
use crate::types::ty::ty::{
    Mutability, Ty, TyKind, TyReference, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor,
};

static REF_STR_TY: LazyLock<Ty> = LazyLock::new(|| {
    Ty::new(TyKind::Reference(TyReference::new(
        Ty::str(),
        Mutability::Immutable,
    )))
});

static MUT_REF_STR_TY: LazyLock<Ty> = LazyLock::new(|| {
    Ty::new(TyKind::Reference(TyReference::new(
        Ty::str(),
        Mutability::Mutable,
    )))
});

/// A diagnostic reported for `element` (or for the range from `element` to `end_element`).
#[derive(Debug, Clone)]
pub struct RsDiagnostic {
    pub element: NodeKey,
    pub end_element: Option<NodeKey>,
    pub kind: RsDiagnosticKind,
}

impl RsDiagnostic {
    pub fn new(element: NodeKey, kind: RsDiagnosticKind) -> RsDiagnostic {
        RsDiagnostic {
            element,
            end_element: None,
            kind,
        }
    }

    pub fn with_end_element(
        element: NodeKey,
        end_element: Option<NodeKey>,
        kind: RsDiagnosticKind,
    ) -> RsDiagnostic {
        RsDiagnostic {
            element,
            end_element,
            kind,
        }
    }

    /// `TypeError` for `element`, capturing the rendering of the types right away if they
    /// contain inference variables.
    pub fn type_error(
        db: &RoverDb,
        element: &impl PsiElement,
        expected_ty: Ty,
        actual_ty: Ty,
    ) -> RsDiagnostic {
        RsDiagnostic::new(
            element.node_key(),
            RsDiagnosticKind::TypeError(TypeError::new(db, element, expected_ty, actual_ty)),
        )
    }

    /// `DuplicateEnumDiscriminant`, reported for the discriminant expression of `variant` (or
    /// for `variant` itself if it has none).
    pub fn duplicate_enum_discriminant(
        db: &RoverDb,
        variant: PsiNode<RsEnumVariant>,
        id: i64,
    ) -> RsDiagnostic {
        todo!()
    }

    /// `ReprForEmptyEnumError`, reported for the name of the path of the meta item of `attr`
    /// (or for the meta item itself if it has no path).
    pub fn repr_for_empty_enum_error(db: &RoverDb, attr: PsiNode<RsNode>) -> RsDiagnostic {
        todo!()
    }

    /// `DuplicateDefinitionError` for an item named `item_name` in `item_namespace` defined
    /// more than once in `scope`:
    ///
    /// - `E0428`: item vs item
    /// - `E0255`: item vs import
    /// - `E0260`: item vs extern crate
    /// - `E0252`: import vs import
    /// - `E0254`: import vs extern crate
    /// - `E0259`: extern crate vs extern crate
    pub fn duplicate_definition_error(
        element: NodeKey,
        item_namespace: Namespace,
        item_name: SmolStr,
        scope: &impl PsiElement,
        error_code: RsErrorCode,
    ) -> RsDiagnostic {
        RsDiagnostic::new(
            element,
            RsDiagnosticKind::DuplicateDefinitionError {
                item_type: item_namespace.item_name().into(),
                item_name,
                scope_type: format_scope(scope).into(),
                error_code,
            },
        )
    }

    /// `IncorrectVisibilityRestriction`, reported for the path of `vis_restriction`.
    pub fn incorrect_visibility_restriction(
        db: &RoverDb,
        vis_restriction: PsiNode<RsVisRestriction>,
    ) -> RsDiagnostic {
        todo!()
    }

    /// `AsyncNonMoveClosureWithParameters`, reported for the range from the `async` keyword to
    /// the end of `parameter_list`.
    pub fn async_non_move_closure_with_parameters(
        async_element: NodeKey,
        parameter_list: PsiNode<RsValueParameterList>,
    ) -> RsDiagnostic {
        RsDiagnostic::with_end_element(
            async_element,
            Some(parameter_list.node_key()),
            RsDiagnosticKind::AsyncNonMoveClosureWithParameters { parameter_list },
        )
    }

    /// `ModuleNotFound`, reported for the name of `mod_decl`.
    pub fn module_not_found(db: &RoverDb, mod_decl: PsiNode<RsModDeclItem>) -> RsDiagnostic {
        todo!()
    }

    /// `NonExhaustiveMatch`, reported for the `match` keyword of `match_expr`. `patterns` are
    /// the missing patterns.
    pub fn non_exhaustive_match(
        db: &RoverDb,
        match_expr: PsiNode<RsMatchExpr>,
        patterns: Vec<Pattern>,
    ) -> RsDiagnostic {
        todo!()
    }

    /// `ExpectedFunction`, reported for the callee of `call_expr`.
    pub fn expected_function(db: &RoverDb, call_expr: PsiNode<RsCallExpr>) -> RsDiagnostic {
        todo!()
    }

    /// The range the diagnostic is reported for: from the start of `element` to the end of
    /// `end_element`, or the range of `element`.
    pub fn text_range(&self) -> TextRange {
        match self.end_element {
            Some(end_element) => {
                TextRange::new(self.element.ptr.range.start(), end_element.ptr.range.end())
            }
            None => self.element.ptr.range,
        }
    }

    /// Computes the severity, error code, messages and fixes of the diagnostic. The fixes are
    /// the [`FixDescriptor`]s the diagnostic carries; fixes computed from the code are added by
    /// the IDE layer.
    pub fn prepare(&self, db: &RoverDb) -> PreparedAnnotation {
        todo!()
    }

    pub fn inspection_class(&self) -> RsDiagnosticInspectionClass {
        match self.kind {
            RsDiagnosticKind::TypeError(_) => RsDiagnosticInspectionClass::RsTypeCheckInspection,
            RsDiagnosticKind::DerefError { .. } => {
                RsDiagnosticInspectionClass::RsExperimentalChecksInspection
            }
            _ => RsDiagnosticInspectionClass::RsErrorAnnotator,
        }
    }
}

/// The inspection (or annotator) a diagnostic is reported by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum RsDiagnosticInspectionClass {
    RsErrorAnnotator,
    RsTypeCheckInspection,
    RsExperimentalChecksInspection,
}

/// A mismatched types error. `description` captures the rendering of the types when they
/// contain inference variables, which are resolved to more specific types later.
#[derive(Debug, Clone)]
pub struct TypeError {
    pub expected_ty: Ty,
    pub actual_ty: Ty,
    pub description: Option<String>,
}

impl TypeError {
    pub fn new(
        db: &RoverDb,
        element: &impl PsiElement,
        expected_ty: Ty,
        actual_ty: Ty,
    ) -> TypeError {
        todo!()
    }

    pub fn is_actual_ty_numeric(&self) -> bool {
        todo!()
    }

    /// Whether `expected_ty: From<actual_ty>` holds.
    pub fn is_from_actual_impl_for_expected(
        &self,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> bool {
        todo!()
    }

    /// The `Error` type of `ty: TryFrom<actual_ty>`, if it holds.
    pub fn err_ty_of_try_from_actual_impl_for_ty(
        &self,
        ty: &Ty,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> Option<Ty> {
        todo!()
    }

    /// The `Err` type of `ty: FromStr` if `actual_ty` coerces to `str`.
    pub fn if_actual_is_str_get_err_ty_of_from_str_impl_for_ty(
        &self,
        ty: &Ty,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> Option<Ty> {
        todo!()
    }

    /// Whether `actual_ty` (or a type it dereferences to) is `ToOwned<Owned = expected_ty>`.
    pub fn is_to_owned_impl_with_expected_for_actual(
        &self,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> bool {
        todo!()
    }

    pub fn is_to_string_impl_for_actual(
        &self,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> bool {
        todo!()
    }

    /// Whether `actual_ty` (or a type it dereferences to) implements `trait_<ty.referenced>`.
    pub fn is_trait_with_ty_subst_impl_for_actual(
        &self,
        lookup: &ImplLookup<'_>,
        trait_: Option<&PsiNode<RsTraitItem>>,
        ty: &TyReference,
    ) -> bool {
        todo!()
    }

    /// Tries to find a "path" from `actual_ty` to `expected_ty` through dereferences and
    /// references, returned as the number of dereferences and the mutabilities of the
    /// references to apply after them.
    ///
    /// The coercion sequence of `actual_ty` is matched against the types that lead to
    /// `expected_ty` by adding references: for `expected_ty = &mut &i32` these are
    /// `&mut &i32`, `&i32` and `i32`, reached with the references `[mutable, immutable]` cut
    /// at index 0, 1 and 2 respectively. The first type of the coercion sequence that is
    /// among them gives the path, which is rejected if a final mutable reference contradicts
    /// the mutability of `element`.
    pub fn deref_ref_path_from_actual_to_expected(
        &self,
        db: &RoverDb,
        lookup: &ImplLookup<'_>,
        element: &impl RsElement,
    ) -> Option<(usize, Vec<Mutability>)> {
        todo!()
    }
}

impl TypeFoldable for TypeError {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> TypeError {
        todo!()
    }
}

impl TypeVisitable for TypeError {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.expected_ty.visit_with(visitor) || self.actual_ty.visit_with(visitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvalidStartAttrError {
    ReturnMismatch,
    InvalidOwner,
    /// `num` is the index of the invalid parameter, or `-1` for a wrong parameter count.
    InvalidParam {
        num: i32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FunctionType {
    VariadicFunction,
    Function,
    Closure,
}

impl FunctionType {
    pub fn variadic(self) -> bool {
        matches!(self, FunctionType::VariadicFunction)
    }

    pub fn error_code(self) -> RsErrorCode {
        match self {
            FunctionType::VariadicFunction => RsErrorCode::E0060,
            FunctionType::Function => RsErrorCode::E0061,
            FunctionType::Closure => RsErrorCode::E0057,
        }
    }
}

/// The kind of constant context an expression is evaluated in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsConstContextKind {
    Constant(PsiNode<RsConstant>),
    ConstFn(PsiNode<RsFunction>),
    EnumVariantDiscriminant(PsiNode<RsEnumVariant>),
    ArraySize,
    ConstGenericArgument,
}

/// An associated type binding missing from a trait reference, e.g. `Item` in `dyn Iterator`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MissingAssocTypeBinding {
    pub name: SmolStr,
    pub trait_: SmolStr,
}

/// The diagnostics. Each variant holds the data of the IntelliJ-Rust `RsDiagnostic` subclass
/// of the same name, except for the reported (start and end) elements, which live in
/// [`RsDiagnostic`]. Elements of a more specific type than `PsiElement` are kept as typed
/// handles under their original parameter names.
#[derive(Debug, Clone)]
pub enum RsDiagnosticKind {
    TypeError(TypeError),
    DerefError {
        ty: Ty,
    },
    AccessError {
        error_code: RsErrorCode,
        item_type: SmolStr,
        fix: Option<FixDescriptor>,
    },
    StructFieldAccessError {
        field_name: SmolStr,
        struct_name: SmolStr,
        fix: Option<FixDescriptor>,
    },
    UnsafeError {
        element: PsiNode<RsExpr>,
        message: String,
    },
    TypePlaceholderForbiddenError,
    ImplDropForNonAdtError,
    SelfInStaticMethodError {
        function: PsiNode<RsFunction>,
    },
    UnnecessaryVisibilityQualifierError {
        element: PsiNode<RsVis>,
    },
    UnsafeNegativeImplementationError,
    UnsafeTraitImplError {
        trait_name: SmolStr,
    },
    TraitMissingUnsafeImplError {
        trait_name: SmolStr,
    },
    /// `attr` is an `RsAttr` (inner or outer attribute).
    IncorrectlyPlacedInlineAttr {
        attr: PsiNode<RsNode>,
    },
    TraitMissingUnsafeImplAttributeError {
        attr_requiring_unsafe_impl: SmolStr,
    },
    /// `member` is an `RsAbstractable`.
    UnknownMemberInTraitError {
        member: PsiNode<RsNode>,
        trait_name: SmolStr,
    },
    /// `member` is an `RsAbstractable`.
    MismatchMemberInTraitImplError {
        member: PsiNode<RsNode>,
        trait_name: SmolStr,
    },
    ImplBothCopyAndDropError,
    DeclMissingFromTraitError {
        fn_: PsiNode<RsFunction>,
        super_fn: PsiNode<RsFunction>,
        self_parameter: PsiNode<RsSelfParameter>,
    },
    DeclMissingFromImplError {
        fn_: PsiNode<RsFunction>,
        super_fn: PsiNode<RsFunction>,
        self_parameter: PsiNode<RsSelfParameter>,
    },
    ExplicitCallToDrop,
    TraitParamCountMismatchError {
        fn_: PsiNode<RsFunction>,
        trait_name: SmolStr,
        params_count: usize,
        super_params_count: usize,
    },
    CastAsBoolError {
        cast_expr: PsiNode<RsCastExpr>,
    },
    ConstItemReferToStaticError {
        element: AnyRsElement,
        const_context: RsConstContextKind,
    },
    IncorrectFunctionArgumentCountError {
        expected_count: usize,
        real_count: usize,
        function_type: FunctionType,
        fixes: Vec<QuickFixWithRange>,
    },
    ReturnMustHaveValueError,
    DuplicateEnumDiscriminant {
        variant: PsiNode<RsEnumVariant>,
        id: i64,
    },
    /// `attr` is an `RsAttr` (inner or outer attribute).
    ReprForEmptyEnumError {
        attr: PsiNode<RsNode>,
    },
    DuplicateFieldError {
        field_name: SmolStr,
    },
    InvalidStartAttrError(InvalidStartAttrError),
    ReservedLifetimeNameError {
        lifetime_name: SmolStr,
    },
    LoopOnlyKeywordUsedInClosureError,
    LoopOnlyKeywordUsedOutsideOfLoopError,
    DuplicateBindingError {
        field_name: SmolStr,
    },
    RepeatedIdentifierInPattern {
        repeated_identifier: PsiNode<RsPatBinding>,
        name: SmolStr,
    },
    DuplicateGenericParameterError {
        generic_param_name: SmolStr,
    },
    NotTraitError {
        found: AnyRsItemElement,
    },
    DuplicateAssociatedItemError {
        field_name: SmolStr,
    },
    DuplicateDefinitionError {
        item_type: SmolStr,
        item_name: SmolStr,
        scope_type: SmolStr,
        error_code: RsErrorCode,
    },
    ImplSizedError,
    ImplUnsizeError,
    ConstTraitFnError,
    /// `element` is an `RsMandatoryReferenceElement`.
    UndeclaredLabelError {
        element: PsiNode<RsNode>,
    },
    /// `element` is an `RsMandatoryReferenceElement`.
    UnreachableLabelError {
        element: PsiNode<RsNode>,
    },
    UndeclaredLifetimeError {
        lifetime: PsiNode<RsLifetime>,
    },
    TraitItemsMissingImplError {
        missing: String,
        impl_: PsiNode<RsImplItem>,
    },
    CrateNotFoundError {
        crate_name: SmolStr,
    },
    TraitIsNotImplemented {
        element: AnyRsElement,
        description: String,
        fixes: Vec<FixDescriptor>,
    },
    SizedTraitIsNotImplemented {
        element: PsiNode<RsTypeReference>,
        ty: Ty,
    },
    SuperTraitIsNotImplemented {
        element: PsiNode<RsTraitRef>,
        type_: Ty,
        missing_trait: SmolStr,
        fix: Option<QuickFixWithRange>,
    },
    ExperimentalFeature {
        message: String,
        fixes: Vec<FixDescriptor>,
    },
    RemovedFeature {
        message: String,
        fixes: Vec<FixDescriptor>,
    },
    UndeclaredTypeOrModule,
    MissingLifetimeSpecifier,
    WrongNumberOfLifetimeArguments {
        expected_lifetimes: usize,
        actual_lifetimes: usize,
    },
    WrongNumberOfGenericArguments {
        error_text: String,
        fixes: Vec<FixDescriptor>,
    },
    WrongOrderOfGenericArguments {
        error_text: String,
        fixes: Vec<FixDescriptor>,
    },
    WrongNumberOfGenericParameters {
        error_text: String,
    },
    ImplForNonAdtError,
    InclusiveRangeWithNoEndError,
    InvalidReprAlign {
        message: String,
        fixes: Vec<FixDescriptor>,
    },
    CannotAssignToImmutable {
        message: String,
        fix: Option<FixDescriptor>,
    },
    CannotReassignToImmutable {
        fix: Option<FixDescriptor>,
    },
    IncorrectVisibilityRestriction {
        vis_restriction: PsiNode<RsVisRestriction>,
    },
    AsyncNonMoveClosureWithParameters {
        parameter_list: PsiNode<RsValueParameterList>,
    },
    RustHasNoIncDecOperator {
        element: AnyRsElement,
    },
    VisibilityRestrictionMustBeAncestorModule,
    ModuleNotFound {
        mod_decl: PsiNode<RsModDeclItem>,
    },
    NonExhaustiveMatch {
        match_expr: PsiNode<RsMatchExpr>,
        patterns: Vec<Pattern>,
    },
    ExpectedFunction {
        call_expr: PsiNode<RsCallExpr>,
    },
    IncorrectlyDeclaredAlignRepresentationHint {
        message: String,
        fixes: Vec<FixDescriptor>,
    },
    UnlabeledControlFlowExpr,
    ReprIntRequired,
    NonStructuralMatchTypeAsConstGenericParameter {
        type_name: SmolStr,
    },
    ImplTraitNotAllowedHere {
        trait_type: PsiNode<RsTraitType>,
        fixes: Vec<FixDescriptor>,
    },
    ImplTraitNotAllowedInPathParams {
        trait_type: PsiNode<RsTraitType>,
    },
    NestedImplTraitNotAllowed {
        trait_type: PsiNode<RsTraitType>,
    },
    /// `declaration` is an `RsFieldsOwner`.
    MissingFieldsInTuplePattern {
        pat: PsiNode<RsPat>,
        declaration: PsiNode<RsNode>,
        expected_amount: usize,
        actual_amount: usize,
    },
    /// `declaration` is an `RsFieldsOwner` and `missing_fields` are `RsFieldDecl`s.
    MissingFieldsInStructPattern {
        pat: PsiNode<RsPat>,
        declaration: PsiNode<RsNode>,
        missing_fields: Vec<PsiNode<RsNode>>,
    },
    ExtraFieldInStructPattern {
        extra_field: PsiNode<RsPatField>,
        kind_name: SmolStr,
    },
    RepeatedFieldInStructPattern {
        repeated_field: PsiNode<RsPatField>,
        name: SmolStr,
    },
    ExtraFieldInTupleStructPattern {
        pat_tuple_struct: PsiNode<RsPatTupleStruct>,
        extra_fields_amount: usize,
        expected_amount: usize,
    },
    MissingFieldsInUnionPattern {
        pat: PsiNode<RsPat>,
    },
    TooManyFieldsInUnionPattern {
        pat: PsiNode<RsPat>,
    },
    MainFunctionNotFound {
        file: PsiNode<RsFileNode>,
        crate_name: SmolStr,
    },
    AsyncMainFunction {
        entry_point_name: SmolStr,
        fixes: Vec<FixDescriptor>,
    },
    NonConstantValueInConstantError,
    LiteralOutOfRange {
        value: String,
        ty: String,
        fix: Option<FixDescriptor>,
    },
    NonConstantCallInConstantError,
    /// `element` is an `RsAttr` (inner or outer attribute).
    DeriveAttrUnsupportedItem {
        element: PsiNode<RsNode>,
    },
    NoAttrParentheses {
        element: PsiNode<RsMetaItem>,
        attr_name: SmolStr,
    },
    ReprAttrUnsupportedItem {
        error_text: String,
    },
    UnrecognizedReprAttribute {
        repr_name: SmolStr,
    },
    InvalidReexport {
        name: SmolStr,
        exported_item: AnyRsItemElement,
    },
    DefaultsConstGenericNotAllowed {
        expr: PsiNode<RsExpr>,
    },
    InherentImplDifferentCrateError,
    TraitImplOrphanRulesError,
    CfgNotPatternIsMalformed {
        fixes: Vec<FixDescriptor>,
    },
    UnknownCfgPredicate {
        name: SmolStr,
        fixes: Vec<FixDescriptor>,
    },
    InvalidAbi {
        element: PsiNode<RsLitExpr>,
        abi_name: SmolStr,
    },
    FeatureAttributeInNonNightlyChannel {
        channel_name: SmolStr,
        quick_fix: Option<FixDescriptor>,
    },
    FeatureAttributeHasBeenRemoved {
        feature_name: SmolStr,
        quick_fix: Option<FixDescriptor>,
    },
    InvalidConstGenericArgument {
        expr: PsiNode<RsExpr>,
    },
    IllegalLifetimeName,
    InvalidLabelName {
        label_name: SmolStr,
    },
    SelfImportNotInUseGroup,
    DuplicateSelfInUseGroup,
    SelfImportInUseGroupWithEmptyPrefix,
    AwaitOutsideAsyncContext {
        fix: Option<FixDescriptor>,
    },
    CannotCaptureDynamicEnvironment {
        fix: Option<FixDescriptor>,
    },
    RecursiveAsyncFunction {
        fix: Option<FixDescriptor>,
    },
    UnknownAssocTypeBinding {
        element: PsiNode<RsAssocTypeBinding>,
        name: SmolStr,
        trait_: SmolStr,
    },
    MissingAssocTypeBindings {
        element: AnyRsElement,
        missing_types: Vec<MissingAssocTypeBinding>,
    },
    ConstOrTypeParamsInExternError {
        kinds: SmolStr,
    },
    PatternArgumentInForeignFunctionError,
    PatternArgumentInFunctionWithoutBodyError,
    PatternArgumentInFunctionPointerTypeError,
    UnsafeInherentImplError {
        fixes: Vec<FixDescriptor>,
    },
    MainWithGenericsError {
        fixes: Vec<FixDescriptor>,
    },
    MultipleRelaxedBoundsError,
    BreakExprInNonLoopError {
        kind: SmolStr,
    },
    /// `element` is an `RsLabelReferenceOwner`.
    BreakContinueInWhileConditionWithoutLoopError {
        element: PsiNode<RsNode>,
        kind: SmolStr,
        fixes: Vec<FixDescriptor>,
    },
    ContinueLabelTargetBlock {
        element: PsiNode<RsContExpr>,
        fixes: Vec<FixDescriptor>,
    },
    AtLeastOneTraitForObjectTypeError,
    ImplCopyForWrongTypeError,
    LiteralValueInsideDeriveError {
        fixes: Vec<FixDescriptor>,
    },
    CannotImplForDynAutoTraitError,
    UnionExprWithWrongFieldCount {
        fixes: Vec<FixDescriptor>,
    },
    TooManyLifetimeBoundsOnTraitObjectError {
        fixes: Vec<FixDescriptor>,
    },
    ReservedIdentifierIsUsed {
        fixes: Vec<FixDescriptor>,
    },
    NestedQuantificationOfLifetimeBoundsError {
        element: PsiNode<RsPolybound>,
        fixes: Vec<FixDescriptor>,
    },
    ManualImplementationOfFnTraitError {
        fn_type: SmolStr,
    },
    OnlyAutoTraitsInTraitObjectError,
    WrongMetaDelimiters {
        fix: FixDescriptor,
    },
    MalformedAttributeInput {
        name: SmolStr,
        suggestions: String,
    },
    AttributeSuffixedLiteral {
        fix: FixDescriptor,
    },
    UnusedAttribute {
        fix: FixDescriptor,
        is_future_warning: bool,
    },
    MultipleAttributes {
        name: SmolStr,
        fix: FixDescriptor,
    },
    VariadicParametersUsedOnNonCABIError,
    MultipleItemsInDeprecatedAttr {
        item_name: SmolStr,
    },
    UnknownItemInDeprecatedAttr {
        item_name: SmolStr,
    },
    IncorrectItemInDeprecatedAttr,
    UseOfMovedValueError {
        fix: Option<FixDescriptor>,
    },
    UseOfUninitializedVariableError {
        fix: Option<FixDescriptor>,
    },
    MoveOutWhileBorrowedError,
    TraitObjectWithNoDyn {
        fix: FixDescriptor,
    },
}

/// The presentation of a diagnostic, computed by [`RsDiagnostic::prepare`].
#[derive(Debug, Clone)]
pub struct PreparedAnnotation {
    pub severity: Severity,
    pub error_code: Option<RsErrorCode>,
    pub header: String,
    pub description: String,
    pub fixes: Vec<QuickFixWithRange>,
    pub text_attributes: Option<RsColor>,
}

impl PreparedAnnotation {
    pub fn new(
        severity: Severity,
        error_code: Option<RsErrorCode>,
        header: String,
        description: String,
        fixes: Vec<QuickFixWithRange>,
        text_attributes: Option<RsColor>,
    ) -> PreparedAnnotation {
        PreparedAnnotation {
            severity,
            error_code,
            header,
            description,
            fixes,
            text_attributes,
        }
    }

    /// The plain text message: the header followed by the error code.
    pub fn message(&self) -> String {
        simple_header(self.error_code, &self.header)
    }

    /// The HTML tooltip: the header with a link to the error code explanation, followed by
    /// the description.
    pub fn full_description(&self) -> String {
        todo!()
    }
}

/// A quick fix that is only available in `availability_range`, if given.
#[derive(Debug, Clone)]
pub struct QuickFixWithRange {
    pub fix: FixDescriptor,
    pub availability_range: Option<TextRange>,
}

/// A description of a quick fix attached to a diagnostic. The IDE layer instantiates the
/// concrete fix when it converts the diagnostic.
#[derive(Debug, Clone)]
pub enum FixDescriptor {
    /// `AddFeatureAttributeFix`: adds `#![feature(<feature_name>)]` to the crate root.
    AddFeatureAttribute {
        feature_name: SmolStr,
        element: NodeKey,
    },
    /// `RemoveStructLiteralFieldFix`.
    RemoveStructLiteralField {
        field: PsiNode<RsStructLiteralField>,
        removing_field_name: String,
    },
    /// `RemoveElementFix`.
    RemoveElement {
        element: NodeKey,
        removing_element_name: String,
    },
    /// `MakePublicFix`; `element` is an `RsVisibilityOwner`.
    MakePublic {
        element: PsiNode<RsNode>,
        element_name: Option<SmolStr>,
        within_one_crate: bool,
    },
    /// `AddMutableFix`; `binding` is an `RsNamedElement`.
    AddMutable { binding: PsiNode<RsNode> },
    /// `RsConvertBlockToLoopFix`.
    ConvertBlockToLoop { element: PsiNode<RsBlockExpr> },
    /// A fix created by the IDE layer itself, passed through the engine unchanged.
    Ide(IdeFix),
}

/// A quick fix object owned by the IDE layer; the engine never looks inside.
#[derive(Clone)]
pub struct IdeFix(pub Arc<dyn Any + Send + Sync>);

impl fmt::Debug for IdeFix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("IdeFix")
    }
}

impl QuickFixWithRange {
    pub fn new(fix: FixDescriptor, availability_range: Option<TextRange>) -> QuickFixWithRange {
        QuickFixWithRange {
            fix,
            availability_range,
        }
    }
}

fn list_of_fixes(fixes: impl IntoIterator<Item = Option<FixDescriptor>>) -> Vec<QuickFixWithRange> {
    fixes
        .into_iter()
        .flatten()
        .map(|fix| QuickFixWithRange::new(fix, None))
        .collect()
}

fn to_quick_fix_info(fixes: &[FixDescriptor]) -> Vec<QuickFixWithRange> {
    fixes
        .iter()
        .map(|fix| QuickFixWithRange::new(fix.clone(), None))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    Info,
    Warn,
    Error,
    UnknownSymbol,
}

macro_rules! error_codes {
    ($($code:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum RsErrorCode {
            $($code,)+
        }

        impl RsErrorCode {
            pub const VALUES: &'static [RsErrorCode] = &[$(RsErrorCode::$code,)+];

            pub fn code(self) -> &'static str {
                match self {
                    $(RsErrorCode::$code => stringify!($code),)+
                }
            }
        }
    };
}

error_codes!(
    E0004, E0013, E0015, E0023, E0025, E0026, E0027, E0040, E0044, E0045, E0046, E0049, E0050,
    E0054, E0057, E0060, E0061, E0069, E0081, E0084, E0106, E0107, E0116, E0117, E0118, E0120,
    E0121, E0124, E0130, E0131, E0132, E0133, E0183, E0184, E0185, E0186, E0191, E0197, E0198,
    E0199, E0200, E0201, E0203, E0206, E0220, E0224, E0225, E0226, E0252, E0254, E0255, E0259,
    E0260, E0261, E0262, E0267, E0268, E0277, E0308, E0316, E0322, E0323, E0324, E0325, E0328,
    E0364, E0365, E0379, E0381, E0382, E0384, E0403, E0404, E0407, E0415, E0416, E0424, E0426,
    E0428, E0429, E0430, E0431, E0433, E0434, E0435, E0437, E0438, E0449, E0451, E0463, E0505,
    E0517, E0518, E0536, E0537, E0538, E0541, E0551, E0552, E0554, E0557, E0561, E0562, E0569,
    E0571, E0583, E0586, E0589, E0590, E0594, E0601, E0603, E0614, E0616, E0618, E0624, E0642,
    E0658, E0666, E0667, E0693, E0695, E0696, E0703, E0704, E0708, E0728, E0732, E0733, E0741,
    E0742, E0747, E0752, E0767, E0774, E0777, E0782, E0784, E0785,
);

impl RsErrorCode {
    pub fn info_url(self) -> String {
        format!("https://doc.rust-lang.org/error-index.html#{}", self.code())
    }
}

impl fmt::Display for RsErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

fn simple_header(error: Option<RsErrorCode>, description: &str) -> String {
    match error {
        Some(error) => RsBundle::message("inspection.message.", &[&description, &error.code()]),
        None => description.to_owned(),
    }
}

fn html_header(error: Option<RsErrorCode>, description: &str) -> String {
    match error {
        Some(error) => format!(
            "{description} [<a href='{}'>{}</a>]",
            error.info_url(),
            error.code()
        ),
        None => description.to_owned(),
    }
}

/// The kind of scope `DuplicateDefinitionError` reports a name to be defined in.
fn format_scope(scope: &impl PsiElement) -> &'static str {
    match scope.kind() {
        SyntaxKind::BLOCK => "block",
        SyntaxKind::FOREIGN_MOD_ITEM => "module",
        SyntaxKind::TRAIT_ITEM => "trait",
        SyntaxKind::ENUM_BODY => "enum",
        _ if AnyRsMod::can_cast(scope.raw_kind()) => "module",
        _ => "scope",
    }
}

/// The error code of `UnknownMemberInTraitError`; `member` is an `RsAbstractable`.
fn unknown_member_in_trait_error_code(member: &PsiNode<RsNode>) -> RsErrorCode {
    match member.kind() {
        SyntaxKind::TYPE_ALIAS => RsErrorCode::E0437,
        SyntaxKind::CONSTANT => RsErrorCode::E0438,
        _ => RsErrorCode::E0407,
    }
}

/// The error code of `MismatchMemberInTraitImplError`; `member` is an `RsAbstractable`.
fn mismatch_member_in_trait_impl_error_code(member: &PsiNode<RsNode>) -> RsErrorCode {
    match member.kind() {
        SyntaxKind::TYPE_ALIAS => RsErrorCode::E0325,
        SyntaxKind::CONSTANT => RsErrorCode::E0323,
        _ => RsErrorCode::E0324,
    }
}

/// The name of the increment or decrement operator `element` belongs to, for
/// `RustHasNoIncDecOperator`.
fn inc_dec_operator_name(db: &RoverDb, element: &AnyRsElement) -> &'static str {
    todo!()
}

/// The `TypeError` description: the expected and the found type, rendered with qualified
/// names where their short names would be ambiguous.
fn expected_found(
    db: &RoverDb,
    element: &impl PsiElement,
    expected_ty: &Ty,
    actual_ty: &Ty,
) -> String {
    todo!()
}

/// The declaration of `self_parameter` without its type: `self`, `&self`, `mut self` or
/// `&mut self`.
fn canonical_decl(db: &RoverDb, self_parameter: &PsiNode<RsSelfParameter>) -> String {
    todo!()
}

fn rendered(
    db: &RoverDb,
    ty: &Ty,
    use_qualified_name: &IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
) -> String {
    todo!()
}

/// The items referenced by `tys` that have to be rendered with qualified names in the context
/// of `element`.
fn get_conflicting_names(
    db: &RoverDb,
    element: &impl PsiElement,
    tys: &[Ty],
) -> IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher> {
    todo!()
}

/// The ABIs accepted in `extern "..."`, with the compiler features required to use them.
pub static SUPPORTED_CALLING_CONVENTIONS: LazyLock<
    IndexMap<&'static str, Option<&'static CompilerFeature>>,
> = LazyLock::new(|| {
    [
        ("Rust", None),
        ("C", None),
        ("C-unwind", Some(CompilerFeature::c_unwind())),
        ("cdecl", None),
        ("stdcall", None),
        ("stdcall-unwind", Some(CompilerFeature::c_unwind())),
        ("fastcall", None),
        ("vectorcall", Some(CompilerFeature::abi_vectorcall())),
        ("thiscall", Some(CompilerFeature::abi_thiscall())),
        ("thiscall-unwind", Some(CompilerFeature::c_unwind())),
        ("aapcs", None),
        ("win64", None),
        ("sysv64", None),
        ("ptx-kernel", Some(CompilerFeature::abi_ptx())),
        (
            "msp430-interrupt",
            Some(CompilerFeature::abi_msp430_interrupt()),
        ),
        ("x86-interrupt", Some(CompilerFeature::abi_x86_interrupt())),
        ("amdgpu-kernel", Some(CompilerFeature::abi_amdgpu_kernel())),
        ("efiapi", Some(CompilerFeature::abi_efiapi())),
        ("avr-interrupt", Some(CompilerFeature::abi_avr_interrupt())),
        (
            "avr-non-blocking-interrupt",
            Some(CompilerFeature::abi_avr_interrupt()),
        ),
        (
            "C-cmse-nonsecure-call",
            Some(CompilerFeature::abi_c_cmse_nonsecure_call()),
        ),
        ("wasm", Some(CompilerFeature::wasm_abi())),
        ("system", None),
        ("system-unwind", Some(CompilerFeature::c_unwind())),
        ("rust-intrinsic", Some(CompilerFeature::intrinsics())),
        ("rust-call", Some(CompilerFeature::unboxed_closures())),
        (
            "platform-intrinsic",
            Some(CompilerFeature::platform_intrinsics()),
        ),
        ("unadjusted", Some(CompilerFeature::abi_unadjusted())),
    ]
    .into_iter()
    .collect()
});

pub trait RsDiagnosticRsElementExt: RsElement {
    /// Whether unstable features can be used at the element: always in the standard library,
    /// elsewhere only with a nightly toolchain of `version`.
    fn are_unstable_features_available(&self, db: &RoverDb, version: &RustcVersion) -> bool;
}

impl<T: RsElement> RsDiagnosticRsElementExt for T {
    fn are_unstable_features_available(&self, db: &RoverDb, version: &RustcVersion) -> bool {
        todo!()
    }
}
