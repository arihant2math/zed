//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsDocAndAttributeOwner.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsBlockExpr, RsBreakExpr, RsConstParameter, RsConstant, RsContExpr, RsEnumItem,
    RsEnumVariant, RsExprStmt, RsExternCrateItem, RsForExpr, RsForeignModItem, RsFunction,
    RsIfExpr, RsImplItem, RsInnerAttr, RsLambdaExpr, RsLetDecl, RsLifetimeParameter, RsLitExpr,
    RsLoopExpr, RsMacro, RsMacro2, RsMacroCall, RsMatchArm, RsMatchExpr, RsMetaItem, RsModDeclItem,
    RsModItem, RsNamedFieldDecl, RsOuterAttr, RsPathExpr, RsPrefixIncExpr, RsRetExpr,
    RsSelfParameter, RsStructItem, RsStructLiteral, RsStructLiteralField, RsTraitAlias,
    RsTraitItem, RsTupleFieldDecl, RsTypeAlias, RsTypeParameter, RsUnaryExpr, RsUnderscoreExpr,
    RsUnitExpr, RsUseItem, RsValueParameter, RsVariadic, RsWhileExpr, RsYieldExpr,
};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::psi::element::{PsiNode, RsElement, RsFileNode, RsNode, StubRef};
use crate::psi::ext::{CfgUtilsExt, RsCodeStatus, RsStubbedNode};
use crate::psi::rs_stability::RsStability;
use crate::stubs::common::RsMetaItemPsiOrStub;
use crate::stubs::stub_implementations::RsStubNode;
use crate::utils::evaluation::{CfgEvaluator, ThreeValuedLogic};

/// An element that can have attributes and doc comments.
pub trait RsDocAndAttributeOwner: RsElement {
    /// The meta items of all attributes of the element, inner attributes included.
    fn raw_meta_items(&self, db: &RoverDb) -> Vec<PsiNode<RsMetaItem>> {
        RsInnerAttributeOwnerRegistry::raw_meta_items(db, &self.psi())
    }

    /// The meta items of the outer attributes of the element, empty for elements that cannot
    /// have outer attributes.
    fn raw_outer_meta_items(&self, db: &RoverDb) -> Vec<PsiNode<RsMetaItem>> {
        RsInnerAttributeOwnerRegistry::raw_outer_meta_items(db, &self.psi())
    }
}

/// An element that can have inner attributes. Outer attributes are always children of the
/// owning node; inner attributes can be either direct children or grandchildren.
pub trait RsInnerAttributeOwner: RsDocAndAttributeOwner {
    fn inner_attr_list(&self, db: &RoverDb) -> Vec<PsiNode<RsInnerAttr>> {
        RsInnerAttributeOwnerRegistry::inner_attrs(db, &self.psi())
    }
}

/// An element with attached outer attributes and documentation comments. Doc comments are
/// syntactic sugar for `#[doc = "..."]` attributes.
pub trait RsOuterAttributeOwner: RsDocAndAttributeOwner {
    fn outer_attr_list(&self, db: &RoverDb) -> Vec<PsiNode<RsOuterAttr>> {
        self.stub_children_of_type(db)
    }
}

any_rs_enum! {
    /// An IntelliJ-Rust `RsDocAndAttributeOwner`.
    AnyRsDocAndAttributeOwner {
        File(RsFileNode) = FILE,
        ValueParameter(RsValueParameter) = VALUE_PARAMETER,
        SelfParameter(RsSelfParameter) = SELF_PARAMETER,
        Variadic(RsVariadic) = VARIADIC,
        LifetimeParameter(RsLifetimeParameter) = LIFETIME_PARAMETER,
        TypeParameter(RsTypeParameter) = TYPE_PARAMETER,
        ConstParameter(RsConstParameter) = CONST_PARAMETER,
        Function(RsFunction) = FUNCTION,
        Constant(RsConstant) = CONSTANT,
        UseItem(RsUseItem) = USE_ITEM,
        ExternCrateItem(RsExternCrateItem) = EXTERN_CRATE_ITEM,
        ModItem(RsModItem) = MOD_ITEM,
        ModDeclItem(RsModDeclItem) = MOD_DECL_ITEM,
        ForeignModItem(RsForeignModItem) = FOREIGN_MOD_ITEM,
        StructItem(RsStructItem) = STRUCT_ITEM,
        EnumItem(RsEnumItem) = ENUM_ITEM,
        EnumVariant(RsEnumVariant) = ENUM_VARIANT,
        NamedFieldDecl(RsNamedFieldDecl) = NAMED_FIELD_DECL,
        TupleFieldDecl(RsTupleFieldDecl) = TUPLE_FIELD_DECL,
        TraitItem(RsTraitItem) = TRAIT_ITEM,
        ImplItem(RsImplItem) = IMPL_ITEM,
        TraitAlias(RsTraitAlias) = TRAIT_ALIAS,
        TypeAlias(RsTypeAlias) = TYPE_ALIAS,
        BlockExpr(RsBlockExpr) = BLOCK_EXPR,
        UnaryExpr(RsUnaryExpr) = UNARY_EXPR,
        PrefixIncExpr(RsPrefixIncExpr) = PREFIX_INC_EXPR,
        LambdaExpr(RsLambdaExpr) = LAMBDA_EXPR,
        StructLiteral(RsStructLiteral) = STRUCT_LITERAL,
        StructLiteralField(RsStructLiteralField) = STRUCT_LITERAL_FIELD,
        PathExpr(RsPathExpr) = PATH_EXPR,
        WhileExpr(RsWhileExpr) = WHILE_EXPR,
        LoopExpr(RsLoopExpr) = LOOP_EXPR,
        ContExpr(RsContExpr) = CONT_EXPR,
        BreakExpr(RsBreakExpr) = BREAK_EXPR,
        ForExpr(RsForExpr) = FOR_EXPR,
        MatchExpr(RsMatchExpr) = MATCH_EXPR,
        MatchArm(RsMatchArm) = MATCH_ARM,
        IfExpr(RsIfExpr) = IF_EXPR,
        RetExpr(RsRetExpr) = RET_EXPR,
        UnitExpr(RsUnitExpr) = UNIT_EXPR,
        UnderscoreExpr(RsUnderscoreExpr) = UNDERSCORE_EXPR,
        ArrayExpr(RsArrayExpr) = ARRAY_EXPR,
        LitExpr(RsLitExpr) = LIT_EXPR,
        YieldExpr(RsYieldExpr) = YIELD_EXPR,
        Macro(RsMacro) = MACRO,
        Macro2(RsMacro2) = MACRO_2,
        MacroCall(RsMacroCall) = MACRO_CALL,
        ExprStmt(RsExprStmt) = EXPR_STMT,
        LetDecl(RsLetDecl) = LET_DECL,
    }
}

any_rs_enum! {
    /// An IntelliJ-Rust `RsOuterAttributeOwner`.
    AnyRsOuterAttributeOwner {
        ValueParameter(RsValueParameter) = VALUE_PARAMETER,
        SelfParameter(RsSelfParameter) = SELF_PARAMETER,
        Variadic(RsVariadic) = VARIADIC,
        LifetimeParameter(RsLifetimeParameter) = LIFETIME_PARAMETER,
        TypeParameter(RsTypeParameter) = TYPE_PARAMETER,
        ConstParameter(RsConstParameter) = CONST_PARAMETER,
        Function(RsFunction) = FUNCTION,
        Constant(RsConstant) = CONSTANT,
        UseItem(RsUseItem) = USE_ITEM,
        ExternCrateItem(RsExternCrateItem) = EXTERN_CRATE_ITEM,
        ModItem(RsModItem) = MOD_ITEM,
        ModDeclItem(RsModDeclItem) = MOD_DECL_ITEM,
        ForeignModItem(RsForeignModItem) = FOREIGN_MOD_ITEM,
        StructItem(RsStructItem) = STRUCT_ITEM,
        EnumItem(RsEnumItem) = ENUM_ITEM,
        EnumVariant(RsEnumVariant) = ENUM_VARIANT,
        NamedFieldDecl(RsNamedFieldDecl) = NAMED_FIELD_DECL,
        TupleFieldDecl(RsTupleFieldDecl) = TUPLE_FIELD_DECL,
        TraitItem(RsTraitItem) = TRAIT_ITEM,
        ImplItem(RsImplItem) = IMPL_ITEM,
        TraitAlias(RsTraitAlias) = TRAIT_ALIAS,
        TypeAlias(RsTypeAlias) = TYPE_ALIAS,
        BlockExpr(RsBlockExpr) = BLOCK_EXPR,
        UnaryExpr(RsUnaryExpr) = UNARY_EXPR,
        PrefixIncExpr(RsPrefixIncExpr) = PREFIX_INC_EXPR,
        LambdaExpr(RsLambdaExpr) = LAMBDA_EXPR,
        StructLiteral(RsStructLiteral) = STRUCT_LITERAL,
        StructLiteralField(RsStructLiteralField) = STRUCT_LITERAL_FIELD,
        PathExpr(RsPathExpr) = PATH_EXPR,
        WhileExpr(RsWhileExpr) = WHILE_EXPR,
        LoopExpr(RsLoopExpr) = LOOP_EXPR,
        ContExpr(RsContExpr) = CONT_EXPR,
        BreakExpr(RsBreakExpr) = BREAK_EXPR,
        ForExpr(RsForExpr) = FOR_EXPR,
        MatchExpr(RsMatchExpr) = MATCH_EXPR,
        MatchArm(RsMatchArm) = MATCH_ARM,
        IfExpr(RsIfExpr) = IF_EXPR,
        RetExpr(RsRetExpr) = RET_EXPR,
        UnitExpr(RsUnitExpr) = UNIT_EXPR,
        UnderscoreExpr(RsUnderscoreExpr) = UNDERSCORE_EXPR,
        ArrayExpr(RsArrayExpr) = ARRAY_EXPR,
        LitExpr(RsLitExpr) = LIT_EXPR,
        YieldExpr(RsYieldExpr) = YIELD_EXPR,
        Macro(RsMacro) = MACRO,
        Macro2(RsMacro2) = MACRO_2,
        MacroCall(RsMacroCall) = MACRO_CALL,
        ExprStmt(RsExprStmt) = EXPR_STMT,
        LetDecl(RsLetDecl) = LET_DECL,
    }
}

any_rs_enum! {
    /// An IntelliJ-Rust `RsInnerAttributeOwner`.
    AnyRsInnerAttributeOwner {
        File(RsFileNode) = FILE,
        Function(RsFunction) = FUNCTION,
        ModItem(RsModItem) = MOD_ITEM,
        ForeignModItem(RsForeignModItem) = FOREIGN_MOD_ITEM,
        TraitItem(RsTraitItem) = TRAIT_ITEM,
        ImplItem(RsImplItem) = IMPL_ITEM,
    }
}

macro_rules! outer_attribute_owners {
    ($($node:ty),+ $(,)?) => {
        $(
            impl RsDocAndAttributeOwner for PsiNode<$node> {}

            impl RsOuterAttributeOwner for PsiNode<$node> {}
        )+
    };
}

outer_attribute_owners!(
    RsValueParameter,
    RsSelfParameter,
    RsVariadic,
    RsLifetimeParameter,
    RsTypeParameter,
    RsConstParameter,
    RsFunction,
    RsConstant,
    RsUseItem,
    RsExternCrateItem,
    RsModItem,
    RsModDeclItem,
    RsForeignModItem,
    RsStructItem,
    RsEnumItem,
    RsEnumVariant,
    RsNamedFieldDecl,
    RsTupleFieldDecl,
    RsTraitItem,
    RsImplItem,
    RsTraitAlias,
    RsTypeAlias,
    RsBlockExpr,
    RsUnaryExpr,
    RsPrefixIncExpr,
    RsLambdaExpr,
    RsStructLiteral,
    RsStructLiteralField,
    RsPathExpr,
    RsWhileExpr,
    RsLoopExpr,
    RsContExpr,
    RsBreakExpr,
    RsForExpr,
    RsMatchExpr,
    RsMatchArm,
    RsIfExpr,
    RsRetExpr,
    RsUnitExpr,
    RsUnderscoreExpr,
    RsArrayExpr,
    RsLitExpr,
    RsYieldExpr,
    RsMacro,
    RsMacro2,
    RsMacroCall,
    RsExprStmt,
    RsLetDecl,
);

impl RsDocAndAttributeOwner for PsiNode<RsFileNode> {}

impl RsInnerAttributeOwner for PsiNode<RsFileNode> {}

impl RsInnerAttributeOwner for PsiNode<RsFunction> {}

impl RsInnerAttributeOwner for PsiNode<RsModItem> {}

impl RsInnerAttributeOwner for PsiNode<RsForeignModItem> {}

impl RsInnerAttributeOwner for PsiNode<RsTraitItem> {}

impl RsInnerAttributeOwner for PsiNode<RsImplItem> {}

impl RsDocAndAttributeOwner for AnyRsDocAndAttributeOwner {}

impl RsDocAndAttributeOwner for AnyRsOuterAttributeOwner {}

impl RsOuterAttributeOwner for AnyRsOuterAttributeOwner {}

impl RsDocAndAttributeOwner for AnyRsInnerAttributeOwner {}

impl RsInnerAttributeOwner for AnyRsInnerAttributeOwner {}

/// Where the inner attributes of the element types that can have them are.
pub struct RsInnerAttributeOwnerRegistry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttrInfo {
    /// The attributes are children of the owner.
    Direct,
    /// The inner attributes are children of the owner's child of the kind.
    Nested(SyntaxKind),
}

impl RsInnerAttributeOwnerRegistry {
    fn info(kind: SyntaxKind) -> Option<AttrInfo> {
        match kind {
            SyntaxKind::FOREIGN_MOD_ITEM | SyntaxKind::MOD_ITEM | SyntaxKind::FILE => {
                Some(AttrInfo::Direct)
            }
            SyntaxKind::FUNCTION => Some(AttrInfo::Nested(SyntaxKind::BLOCK)),
            SyntaxKind::IMPL_ITEM | SyntaxKind::TRAIT_ITEM => {
                Some(AttrInfo::Nested(SyntaxKind::MEMBERS))
            }
            _ => None,
        }
    }

    /// The inner attributes of an inner attribute owner.
    pub fn inner_attrs(db: &RoverDb, psi: &PsiNode<RsNode>) -> Vec<PsiNode<RsInnerAttr>> {
        todo!()
    }

    /// The meta items of all attributes of an attribute owner.
    pub fn raw_meta_items(db: &RoverDb, psi: &PsiNode<RsNode>) -> Vec<PsiNode<RsMetaItem>> {
        todo!()
    }

    /// The meta items of the outer attributes of an attribute owner, empty for elements that
    /// cannot have outer attributes.
    pub fn raw_outer_meta_items(db: &RoverDb, psi: &PsiNode<RsNode>) -> Vec<PsiNode<RsMetaItem>> {
        todo!()
    }

    /// The meta item stubs of all attributes of an attribute owner stub.
    pub fn raw_meta_items_stub<'a>(stub: RsStubNode<'a>) -> Vec<RsStubNode<'a>> {
        todo!()
    }

    /// The meta item stubs of the outer attributes of an attribute owner stub.
    pub fn raw_outer_meta_items_stub<'a>(stub: RsStubNode<'a>) -> Vec<RsStubNode<'a>> {
        stub.raw_outer_meta_items()
    }
}

/// An attribute to add to an element: `name` or `name(arg_text)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Attribute {
    pub name: String,
    pub arg_text: Option<String>,
}

impl Attribute {
    pub fn new(name: impl Into<String>, arg_text: Option<String>) -> Attribute {
        Attribute {
            name: name.into(),
            arg_text,
        }
    }

    pub fn text(&self) -> String {
        match &self.arg_text {
            None => self.name.clone(),
            Some(arg_text) => format!("{}({arg_text})", self.name),
        }
    }
}

pub trait RsDocAndAttributeOwnerExt: RsDocAndAttributeOwner {
    fn find_first_meta_item(&self, db: &RoverDb, name: &str) -> Option<PsiNode<RsMetaItem>>;

    /// The stub of the element if it is an attribute owner stub.
    fn attribute_stub(&self, db: &RoverDb) -> Option<StubRef>;

    /// The attributes of the element after `#[cfg_attr()]` expansion.
    fn query_attributes(&self, db: &RoverDb) -> QueryAttributes<PsiNode<RsMetaItem>> {
        self.get_query_attributes(db, None, self.attribute_stub(db).as_ref(), false)
    }

    /// The attributes of the element after `#[cfg_attr()]` expansion. `explicit_crate` is
    /// passed to avoid triggering resolve.
    fn get_query_attributes(
        &self,
        db: &RoverDb,
        explicit_crate: Option<&CrateRef>,
        stub: Option<&StubRef>,
        outer_attrs_only: bool,
    ) -> QueryAttributes<PsiNode<RsMetaItem>>;

    /// The raw attributes with the attributes under `#[cfg_attr()]` flattened regardless of the
    /// conditions.
    fn get_traversed_raw_attributes(
        &self,
        db: &RoverDb,
        with_cfg_attr_attribute: bool,
    ) -> QueryAttributes<PsiNode<RsMetaItem>> {
        QueryAttributes::new(with_flatten_cfg_attrs_attributes(
            db,
            self.raw_meta_items(db),
            with_cfg_attr_attribute,
        ))
    }

    fn raw_attributes(&self, db: &RoverDb) -> QueryAttributes<PsiNode<RsMetaItem>> {
        QueryAttributes::new(self.raw_meta_items(db))
    }

    /// Whether no `#[cfg()]` attribute disables the element, or the element is inside the body
    /// of an attribute procedural macro call.
    fn is_enabled_by_cfg_self_or_in_attr_proc_macro_body(&self, db: &RoverDb) -> bool {
        self.is_enabled_by_cfg_self_or_in_attr_proc_macro_body_with_crate(db, None)
    }

    fn is_enabled_by_cfg_self_or_in_attr_proc_macro_body_with_crate(
        &self,
        db: &RoverDb,
        crate_: Option<&CrateRef>,
    ) -> bool;

    /// Whether the element is enabled by `#[cfg()]` attributes and is not an attribute
    /// procedural macro call.
    fn exists_after_expansion_self(&self, db: &RoverDb) -> bool {
        self.exists_after_expansion_self_with_crate(db, None)
    }

    fn exists_after_expansion_self_with_crate(
        &self,
        db: &RoverDb,
        crate_: Option<&CrateRef>,
    ) -> bool;

    fn is_enabled_by_cfg_self(&self, db: &RoverDb, crate_: Option<&CrateRef>) -> bool {
        self.evaluate_cfg(db, crate_) != ThreeValuedLogic::False
    }

    fn is_cfg_unknown_self(&self, db: &RoverDb) -> bool {
        self.evaluate_cfg(db, None) == ThreeValuedLogic::Unknown
    }

    /// Evaluates the `#[cfg()]` attributes of the element. `crate_or_null` is passed to avoid
    /// triggering resolve.
    fn evaluate_cfg(&self, db: &RoverDb, crate_or_null: Option<&CrateRef>) -> ThreeValuedLogic {
        let lazy_evaluator = match crate_or_null {
            Some(crate_) => LazyCfgEvaluator::LazyForCrate(crate_.clone()),
            None => LazyCfgEvaluator::Lazy,
        };
        self.evaluate_cfg_lazy_cfg_evaluator(db, &lazy_evaluator)
    }

    fn evaluate_cfg_lazy_cfg_evaluator(
        &self,
        db: &RoverDb,
        lazy_evaluator: &LazyCfgEvaluator,
    ) -> ThreeValuedLogic;
}

impl<T: RsDocAndAttributeOwner + ?Sized> RsDocAndAttributeOwnerExt for T {
    fn find_first_meta_item(&self, db: &RoverDb, name: &str) -> Option<PsiNode<RsMetaItem>> {
        todo!()
    }

    fn attribute_stub(&self, db: &RoverDb) -> Option<StubRef> {
        self.psi().stub(db)
    }

    fn get_query_attributes(
        &self,
        db: &RoverDb,
        explicit_crate: Option<&CrateRef>,
        stub: Option<&StubRef>,
        outer_attrs_only: bool,
    ) -> QueryAttributes<PsiNode<RsMetaItem>> {
        todo!()
    }

    fn is_enabled_by_cfg_self_or_in_attr_proc_macro_body_with_crate(
        &self,
        db: &RoverDb,
        crate_: Option<&CrateRef>,
    ) -> bool {
        if self.get_code_status(db, crate_) == RsCodeStatus::AttrProcMacroCall {
            return true;
        }
        self.evaluate_cfg(db, None) != ThreeValuedLogic::False
    }

    fn exists_after_expansion_self_with_crate(
        &self,
        db: &RoverDb,
        crate_: Option<&CrateRef>,
    ) -> bool {
        todo!()
    }

    fn evaluate_cfg_lazy_cfg_evaluator(
        &self,
        db: &RoverDb,
        lazy_evaluator: &LazyCfgEvaluator,
    ) -> ThreeValuedLogic {
        todo!()
    }
}

pub trait RsDocAndAttributeOwnerRsOuterAttributeOwnerExt: RsOuterAttributeOwner {
    /// The first outer attribute named `name`.
    fn find_outer_attr(&self, db: &RoverDb, name: &str) -> Option<PsiNode<RsOuterAttr>>;

    /// Adds `#[attribute]` before `anchor`, returning the new attribute.
    fn add_outer_attribute(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        attribute: &Attribute,
        anchor: &SyntaxElement,
    ) -> PsiNode<RsOuterAttr>;
}

impl<T: RsOuterAttributeOwner + ?Sized> RsDocAndAttributeOwnerRsOuterAttributeOwnerExt for T {
    fn find_outer_attr(&self, db: &RoverDb, name: &str) -> Option<PsiNode<RsOuterAttr>> {
        todo!()
    }

    fn add_outer_attribute(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        attribute: &Attribute,
        anchor: &SyntaxElement,
    ) -> PsiNode<RsOuterAttr> {
        todo!()
    }
}

pub trait RsDocAndAttributeOwnerRsInnerAttributeOwnerExt: RsInnerAttributeOwner {
    /// Adds `#![attribute]` before `anchor`, returning the new attribute.
    fn add_inner_attribute(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        attribute: &Attribute,
        anchor: &SyntaxElement,
    ) -> PsiNode<RsInnerAttr>;
}

impl<T: RsInnerAttributeOwner + ?Sized> RsDocAndAttributeOwnerRsInnerAttributeOwnerExt for T {
    fn add_inner_attribute(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        attribute: &Attribute,
        anchor: &SyntaxElement,
    ) -> PsiNode<RsInnerAttr> {
        todo!()
    }
}

/// Attribute queries on attribute owner stubs, IntelliJ-Rust's `RsAttributeOwnerStub`
/// extensions.
pub trait RsDocAndAttributeOwnerRsStubNodeExt<'a> {
    /// The attributes of the stub after `#[cfg_attr()]` expansion. `explicit_crate` is passed
    /// to avoid triggering resolve.
    fn get_query_attributes(
        &self,
        db: &RoverDb,
        explicit_crate: Option<&CrateRef>,
        outer_attrs_only: bool,
    ) -> QueryAttributes<RsStubNode<'a>>;

    fn raw_attributes(&self) -> QueryAttributes<RsStubNode<'a>>;

    /// Whether no `#[cfg()]` attribute disables the stub's element.
    fn is_enabled_by_cfg_self(&self, db: &RoverDb, crate_: &CrateRef) -> bool;

    fn evaluate_cfg(&self, db: &RoverDb, crate_or_null: Option<&CrateRef>) -> ThreeValuedLogic;

    fn evaluate_cfg_lazy_cfg_evaluator(
        &self,
        db: &RoverDb,
        lazy_evaluator: &LazyCfgEvaluator,
    ) -> ThreeValuedLogic;
}

impl<'a> RsDocAndAttributeOwnerRsStubNodeExt<'a> for RsStubNode<'a> {
    fn get_query_attributes(
        &self,
        db: &RoverDb,
        explicit_crate: Option<&CrateRef>,
        outer_attrs_only: bool,
    ) -> QueryAttributes<RsStubNode<'a>> {
        todo!()
    }

    fn raw_attributes(&self) -> QueryAttributes<RsStubNode<'a>> {
        QueryAttributes::new(RsInnerAttributeOwnerRegistry::raw_meta_items_stub(*self))
    }

    fn is_enabled_by_cfg_self(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        todo!()
    }

    fn evaluate_cfg(&self, db: &RoverDb, crate_or_null: Option<&CrateRef>) -> ThreeValuedLogic {
        let lazy_evaluator = match crate_or_null {
            Some(crate_) => LazyCfgEvaluator::LazyForCrate(crate_.clone()),
            None => LazyCfgEvaluator::Lazy,
        };
        self.evaluate_cfg_lazy_cfg_evaluator(db, &lazy_evaluator)
    }

    fn evaluate_cfg_lazy_cfg_evaluator(
        &self,
        db: &RoverDb,
        lazy_evaluator: &LazyCfgEvaluator,
    ) -> ThreeValuedLogic {
        todo!()
    }
}

pub trait RsDocAndAttributeOwnerCfgEvaluatorExt {
    /// Replaces every `#[cfg_attr(condition, attrs...)]` by `attrs` if the condition is not
    /// false, or by nothing otherwise, recursively.
    fn expand_cfg_attrs<T: RsMetaItemPsiOrStub>(
        &self,
        db: &RoverDb,
        raw_meta_items: Vec<T>,
    ) -> Vec<T>;
}

impl RsDocAndAttributeOwnerCfgEvaluatorExt for CfgEvaluator {
    fn expand_cfg_attrs<T: RsMetaItemPsiOrStub>(
        &self,
        db: &RoverDb,
        raw_meta_items: Vec<T>,
    ) -> Vec<T> {
        todo!()
    }
}

/// Replaces every `#[cfg_attr(condition, attrs...)]` by `attrs` (preceded by the `cfg_attr`
/// item itself if `with_cfg_attr_attribute`) regardless of the condition.
pub fn with_flatten_cfg_attrs_attributes<T: RsMetaItemPsiOrStub>(
    db: &RoverDb,
    meta_items: Vec<T>,
    with_cfg_attr_attribute: bool,
) -> Vec<T> {
    todo!()
}

/// A boolean attribute property of stubbed elements that is cheap to compute from stubs: it is
/// `false` without looking at attributes if the stub flags say the attribute cannot be there.
pub struct StubbedAttributeProperty<N: RsStubbedNode> {
    from_psi_query: fn(&RoverDb, &QueryAttributes<PsiNode<RsMetaItem>>) -> bool,
    from_stub_query: for<'a> fn(&RoverDb, &QueryAttributes<RsStubNode<'a>>) -> bool,
    may_have: fn(&N::Stub) -> bool,
}

impl<N: RsStubbedNode> StubbedAttributeProperty<N> {
    /// `from_psi_query` and `from_stub_query` compute the property from the attributes of the
    /// element or the stub; `may_have` tells from the stub flags whether the attributes may
    /// contain the relevant attribute at all.
    pub const fn new(
        from_psi_query: fn(&RoverDb, &QueryAttributes<PsiNode<RsMetaItem>>) -> bool,
        from_stub_query: for<'a> fn(&RoverDb, &QueryAttributes<RsStubNode<'a>>) -> bool,
        may_have: fn(&N::Stub) -> bool,
    ) -> StubbedAttributeProperty<N> {
        StubbedAttributeProperty {
            from_psi_query,
            from_stub_query,
            may_have,
        }
    }

    pub fn get_by_stub(
        &self,
        db: &RoverDb,
        stub: RsStubNode<'_>,
        crate_: Option<&CrateRef>,
    ) -> bool {
        todo!()
    }

    pub fn get_by_psi(&self, db: &RoverDb, psi: &PsiNode<N>) -> bool {
        todo!()
    }

    pub fn get_during_indexing(&self, db: &RoverDb, psi: &PsiNode<N>) -> bool
    where
        PsiNode<N>: RsDocAndAttributeOwner,
    {
        (self.from_psi_query)(db, &psi.get_traversed_raw_attributes(db, false))
    }
}

/// Allows querying an attribute owner for specific attributes. Obtained with
/// [`RsDocAndAttributeOwnerExt::query_attributes`], not constructed directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryAttributes<T> {
    pub meta_items: Vec<T>,
}

impl<T> QueryAttributes<T> {
    pub fn new(meta_items: Vec<T>) -> QueryAttributes<T> {
        QueryAttributes { meta_items }
    }

    pub fn empty() -> QueryAttributes<T> {
        QueryAttributes::new(Vec::new())
    }
}

impl<T: RsMetaItemPsiOrStub + Clone> QueryAttributes<T> {
    /// `#[doc(hidden)]`
    pub fn is_doc_hidden(&self, db: &RoverDb) -> bool {
        self.has_attribute_with_arg(db, "doc", "hidden")
    }

    /// `#[cfg(test)]`, `#[cfg(target_has_atomic = "ptr")]`, ...
    pub fn has_cfg_attr(&self, db: &RoverDb) -> bool {
        self.has_attribute(db, "cfg")
    }

    /// `#[attribute_name]`, `#[attribute_name(arg)]`, `#[attribute_name = "Xxx"]`
    pub fn has_attribute(&self, db: &RoverDb, attribute_name: &str) -> bool {
        !self.attrs_by_name(db, attribute_name).is_empty()
    }

    pub fn has_any_of_attributes(&self, db: &RoverDb, names: &[&str]) -> bool {
        todo!()
    }

    /// `#[attribute_name]`
    pub fn has_atom_attribute(&self, db: &RoverDb, attribute_name: &str) -> bool {
        todo!()
    }

    /// `#[attribute_name(arg)]`
    pub fn has_attribute_with_arg(&self, db: &RoverDb, attribute_name: &str, arg: &str) -> bool {
        todo!()
    }

    /// `#[attribute_name = "value"]`
    pub fn has_attribute_with_value(
        &self,
        db: &RoverDb,
        attribute_name: &str,
        value: &str,
    ) -> bool {
        todo!()
    }

    /// The `arg` of the only `#[attribute_name(arg)]`.
    pub fn get_first_arg_of_singular_attribute(
        &self,
        db: &RoverDb,
        attribute_name: &str,
    ) -> Option<SmolStr> {
        todo!()
    }

    /// `#[attribute_name(key = "value")]`
    pub fn has_attribute_with_key_value(
        &self,
        db: &RoverDb,
        attribute_name: &str,
        key: &str,
        value: &str,
    ) -> bool {
        todo!()
    }

    /// The value of the only `#[key = "value"]`.
    pub fn lookup_string_value_for_key(&self, db: &RoverDb, key: &str) -> Option<String> {
        todo!()
    }

    /// `#[lang = "copy"]`
    pub fn lang_attribute(&self, db: &RoverDb) -> Option<String> {
        self.get_string_attributes(db, "lang").into_iter().next()
    }

    pub fn lang_attributes(&self, db: &RoverDb) -> Vec<String> {
        self.get_string_attributes(db, "lang")
    }

    /// `#[derive(Clone)]`, `#[derive(Copy, Clone, Debug)]`
    pub fn derive_attributes(&self, db: &RoverDb) -> Vec<T> {
        self.attrs_by_name(db, "derive")
    }

    /// `#[repr(u16)]`, `#[repr(C, packed)]`, `#[repr(simd)]`, `#[repr(align(8))]`
    pub fn repr_attributes(&self, db: &RoverDb) -> Vec<T> {
        self.attrs_by_name(db, "repr")
    }

    /// `#[deprecated(since, note)]`
    pub fn deprecated_attribute(&self, db: &RoverDb) -> Option<T> {
        self.attrs_by_name(db, "deprecated").into_iter().next()
    }

    pub fn cfg_attributes(&self, db: &RoverDb) -> Vec<T> {
        self.attrs_by_name(db, "cfg")
    }

    pub fn unstable_attributes(&self, db: &RoverDb) -> Vec<T> {
        self.attrs_by_name(db, "unstable")
    }

    /// The values of the `#[attribute_name = "Xxx"]` attributes.
    fn get_string_attributes(&self, db: &RoverDb, attribute_name: &str) -> Vec<String> {
        todo!()
    }

    /// All attributes named `name`.
    pub fn attrs_by_name(&self, db: &RoverDb, name: &str) -> Vec<T> {
        todo!()
    }
}

impl QueryAttributes<PsiNode<RsMetaItem>> {
    /// The stability given by the first `#[stable]` or `#[unstable]` attribute.
    pub fn stability(&self, db: &RoverDb) -> Option<RsStability> {
        todo!()
    }
}

/// Creates the [`CfgEvaluator`] for evaluating the `#[cfg()]` attributes of an element.
#[derive(Clone)]
pub enum LazyCfgEvaluator {
    /// The evaluator of the crate of the element.
    Lazy,
    LazyForCrate(CrateRef),
    NonLazy(CfgEvaluator),
}

impl LazyCfgEvaluator {
    /// The evaluator for `element`, `None` if the element belongs to no real crate.
    pub fn create_evaluator(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
    ) -> Option<CfgEvaluator> {
        todo!()
    }
}

/// Whether `#[cfg()]` and `#[cfg_attr()]` attributes are evaluated, IntelliJ's
/// `org.rust.lang.cfg.attributes` registry key.
const CFG_ATTRIBUTES_ENABLED: bool = true;
