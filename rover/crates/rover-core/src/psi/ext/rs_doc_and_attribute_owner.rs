//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsDocAndAttributeOwner.kt

use std::ops::Deref;
use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsBlockExpr, RsBreakExpr, RsConstParameter, RsConstant, RsContExpr, RsEnumItem,
    RsEnumVariant, RsExprStmt, RsExternCrateItem, RsForExpr, RsForeignModItem, RsFunction,
    RsIfExpr, RsImplItem, RsInnerAttr, RsLambdaExpr, RsLetDecl, RsLifetimeParameter, RsLitExpr,
    RsLoopExpr, RsMacro, RsMacro2, RsMacroCall, RsMatchArm, RsMatchExpr, RsMetaItem, RsModDeclItem,
    RsModItem, RsNamedFieldDecl, RsOuterAttr, RsPatField, RsPathExpr, RsPrefixIncExpr, RsRetExpr,
    RsSelfParameter, RsStructItem, RsStructLiteral, RsStructLiteralField, RsTraitAlias,
    RsTraitItem, RsTupleFieldDecl, RsTypeAlias, RsTypeParameter, RsUnaryExpr, RsUnderscoreExpr,
    RsUnitExpr, RsUseItem, RsValueParameter, RsVariadic, RsWhileExpr, RsYieldExpr,
};
use rover_syntax::green::{GreenNode, RawSyntaxKind};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::crate_::{CrateExt, CrateRef};
use crate::psi::element::{
    FromPsiNode, PsiElement, PsiNode, RsElement, RsFileNode, RsNode, StubRef,
};
use crate::psi::ext::rs_attr_proc_macro_owner::has_expanded_attr_macro;
use crate::psi::ext::{
    AnyRsAttr, AnyRsAttrProcMacroOwner, CfgUtilsExt, RsAttr, RsCodeStatus, RsElementExt,
    RsMetaItemRsMetaItemPsiOrStubExt, RsStubbedNode,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::psi::rs_psi_factory::RsPsiFactory;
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
        PatField(RsPatField) = PAT_FIELD,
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
        PatField(RsPatField) = PAT_FIELD,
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
    RsPatField,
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
        match RsInnerAttributeOwnerRegistry::info(psi.kind()) {
            Some(AttrInfo::Direct) => psi.stub_children_of_type(db),
            Some(AttrInfo::Nested(kind)) => stub_child_of_kind(db, psi, kind)
                .map(|holder| holder.stub_children_of_type(db))
                .unwrap_or_default(),
            None => {
                tracing::error!("Inner attributes for type {psi:?} are not registered");
                Vec::new()
            }
        }
    }

    fn all_attrs(db: &RoverDb, psi: &PsiNode<RsNode>) -> Vec<AnyRsAttr> {
        match RsInnerAttributeOwnerRegistry::info(psi.kind()) {
            None | Some(AttrInfo::Direct) => psi.stub_children_of_type(db),
            Some(AttrInfo::Nested(_)) => {
                let mut attrs: Vec<AnyRsAttr> = Vec::new();
                if AnyRsOuterAttributeOwner::can_cast(psi.raw_kind()) {
                    attrs.extend(
                        psi.stub_children_of_type::<PsiNode<RsOuterAttr>>(db)
                            .into_iter()
                            .map(AnyRsAttr::from),
                    );
                }
                if AnyRsInnerAttributeOwner::can_cast(psi.raw_kind()) {
                    attrs.extend(
                        RsInnerAttributeOwnerRegistry::inner_attrs(db, psi)
                            .into_iter()
                            .map(AnyRsAttr::from),
                    );
                }
                attrs
            }
        }
    }

    /// The meta items of all attributes of an attribute owner.
    pub fn raw_meta_items(db: &RoverDb, psi: &PsiNode<RsNode>) -> Vec<PsiNode<RsMetaItem>> {
        if psi
            .as_ast()
            .is_some_and(|node| !may_have_attrs(node.syntax()))
        {
            return Vec::new();
        }
        RsInnerAttributeOwnerRegistry::all_attrs(db, psi)
            .iter()
            .filter_map(|attr| attr.meta_item(db))
            .collect()
    }

    /// The meta items of the outer attributes of an attribute owner, empty for elements that
    /// cannot have outer attributes.
    pub fn raw_outer_meta_items(db: &RoverDb, psi: &PsiNode<RsNode>) -> Vec<PsiNode<RsMetaItem>> {
        if !AnyRsOuterAttributeOwner::can_cast(psi.raw_kind())
            || psi
                .as_ast()
                .is_some_and(|node| !may_have_attrs(node.syntax()))
        {
            return Vec::new();
        }
        psi.stub_children_of_type::<PsiNode<RsOuterAttr>>(db)
            .iter()
            .filter_map(|attr| attr.meta_item(db))
            .collect()
    }

    /// The meta item stubs of all attributes of an attribute owner stub.
    pub fn raw_meta_items_stub<'a>(stub: RsStubNode<'a>) -> Vec<RsStubNode<'a>> {
        stub.raw_meta_items()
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

    /// The attributes of the element after `#[cfg_attr()]` expansion by `evaluator` instead of
    /// the evaluator of the containing crate.
    fn get_query_attributes_with_evaluator(
        &self,
        db: &RoverDb,
        evaluator: &CfgEvaluator,
        stub: Option<&StubRef>,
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
        self.raw_meta_items(db)
            .into_iter()
            .find(|meta| is_named(db, meta, name))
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
        let crate_ = || {
            explicit_crate
                .cloned()
                .or_else(|| self.containing_crate(db).as_not_fake())
        };
        query_attributes_with(self, db, stub, outer_attrs_only, || {
            crate_().map(|crate_| CfgEvaluator::for_crate(db, &*crate_))
        })
    }

    fn get_query_attributes_with_evaluator(
        &self,
        db: &RoverDb,
        evaluator: &CfgEvaluator,
        stub: Option<&StubRef>,
    ) -> QueryAttributes<PsiNode<RsMetaItem>> {
        query_attributes_with(self, db, stub, false, || Some(evaluator))
    }

    fn is_enabled_by_cfg_self_or_in_attr_proc_macro_body_with_crate(
        &self,
        db: &RoverDb,
        crate_: Option<&CrateRef>,
    ) -> bool {
        // Without attributes, the element is enabled by cfg whatever the status of its code
        if self
            .psi()
            .as_ast()
            .is_some_and(|node| !may_have_attrs(node.syntax()))
        {
            return true;
        }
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
        if self.evaluate_cfg(db, crate_) == ThreeValuedLogic::False {
            return false;
        }
        let Some(owner) = AnyRsAttrProcMacroOwner::from_psi_node(self.psi()) else {
            return true;
        };
        let stub_ref = owner.attribute_stub(db);
        let stub = stub_ref
            .as_ref()
            .and_then(attribute_owner_stub)
            .and_then(|stub| stub.payload().as_attribute_owner());
        let attribute = ProcMacroAttribute::get_proc_macro_attribute(
            db,
            &owner,
            stub,
            crate_.map(|crate_| &**crate_),
            false,
            false,
        );
        !has_expanded_attr_macro(db, &owner, attribute.as_ref())
    }

    fn evaluate_cfg_lazy_cfg_evaluator(
        &self,
        db: &RoverDb,
        lazy_evaluator: &LazyCfgEvaluator,
    ) -> ThreeValuedLogic {
        if !CFG_ATTRIBUTES_ENABLED {
            return ThreeValuedLogic::True;
        }
        let psi = self.psi();
        // `RsFile.crate` -> `RsFile.declaration` -> `RsModDeclItem.resolve` ->
        // `RsFile.isEnabledByCfg` -> `RsFile.crate` would be a cycle.
        if matches!(lazy_evaluator, LazyCfgEvaluator::Lazy) && psi.kind() == SyntaxKind::FILE {
            return ThreeValuedLogic::True;
        }
        if psi
            .as_ast()
            .is_some_and(|node| !may_have_attrs(node.syntax()))
        {
            return ThreeValuedLogic::True;
        }
        let stub_ref = self.attribute_stub(db);
        match stub_ref.as_ref().and_then(attribute_owner_stub) {
            Some(stub) => {
                let Some(owner) = stub.payload().as_attribute_owner() else {
                    return ThreeValuedLogic::True;
                };
                if !owner.may_have_cfg() {
                    return ThreeValuedLogic::True;
                }
                let Some(evaluator) = lazy_evaluator.create_evaluator(db, &psi) else {
                    return ThreeValuedLogic::True;
                };
                evaluate_cfg_attributes(db, &evaluator, stub.raw_meta_items(), owner.has_cfg_attr())
            }
            None => {
                let raw_meta_items = self.raw_meta_items(db);
                if raw_meta_items.is_empty() {
                    return ThreeValuedLogic::True;
                }
                let Some(evaluator) = lazy_evaluator.create_evaluator(db, &psi) else {
                    return ThreeValuedLogic::True;
                };
                evaluate_cfg_attributes(db, &evaluator, raw_meta_items, true)
            }
        }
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
        self.outer_attr_list(db).into_iter().find(|attr| {
            attr.meta_item(db)
                .is_some_and(|meta| is_named(db, &meta, name))
        })
    }

    fn add_outer_attribute(
        &self,
        _db: &RoverDb,
        editor: &mut SyntaxEditor,
        attribute: &Attribute,
        anchor: &SyntaxElement,
    ) -> PsiNode<RsOuterAttr> {
        let attr = RsPsiFactory::new().create_outer_attr(&attribute.text());
        editor.insert_before(anchor.clone(), attr.syntax().clone());
        PsiNode::new(attr)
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
        _db: &RoverDb,
        editor: &mut SyntaxEditor,
        attribute: &Attribute,
        anchor: &SyntaxElement,
    ) -> PsiNode<RsInnerAttr> {
        let attr = RsPsiFactory::new().create_inner_attr(&attribute.text());
        editor.insert_before(anchor.clone(), attr.syntax().clone());
        PsiNode::new(attr)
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
        QueryAttributes::new(stub_query_attributes(db, *self, outer_attrs_only, || {
            explicit_crate.map(|crate_| CfgEvaluator::for_crate(db, &**crate_))
        }))
    }

    fn raw_attributes(&self) -> QueryAttributes<RsStubNode<'a>> {
        QueryAttributes::new(RsInnerAttributeOwnerRegistry::raw_meta_items_stub(*self))
    }

    fn is_enabled_by_cfg_self(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        if self
            .payload()
            .as_attribute_owner()
            .is_some_and(|owner| !owner.may_have_cfg())
        {
            return true;
        }
        RsDocAndAttributeOwnerRsStubNodeExt::evaluate_cfg(self, db, Some(crate_))
            != ThreeValuedLogic::False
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
        if !CFG_ATTRIBUTES_ENABLED {
            return ThreeValuedLogic::True;
        }
        let owner = self.payload().as_attribute_owner();
        if owner.is_some_and(|owner| !owner.may_have_cfg()) {
            return ThreeValuedLogic::True;
        }
        let Some(evaluator) = lazy_evaluator.create_evaluator_for_stub(db) else {
            return ThreeValuedLogic::True;
        };
        let has_cfg_attr = owner.is_none_or(|owner| owner.has_cfg_attr());
        evaluate_cfg_attributes(db, &evaluator, self.raw_meta_items(), has_cfg_attr)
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
        let mut result = Vec::new();
        for meta in raw_meta_items {
            if !is_named(db, &meta, "cfg_attr") {
                result.push(meta);
                continue;
            }
            let mut args = meta.meta_item_args_list(db).into_iter();
            let Some(condition) = args.next() else {
                continue;
            };
            if self.evaluate_condition(db, &condition) != ThreeValuedLogic::False {
                result.extend(self.expand_cfg_attrs(db, args.collect()));
            }
        }
        result
    }
}

/// Replaces every `#[cfg_attr(condition, attrs...)]` by `attrs` (preceded by the `cfg_attr`
/// item itself if `with_cfg_attr_attribute`) regardless of the condition.
pub fn with_flatten_cfg_attrs_attributes<T: RsMetaItemPsiOrStub>(
    db: &RoverDb,
    meta_items: Vec<T>,
    with_cfg_attr_attribute: bool,
) -> Vec<T> {
    let mut result = Vec::new();
    for meta in meta_items {
        if !is_named(db, &meta, "cfg_attr") {
            result.push(meta);
            continue;
        }
        let nested = meta.meta_item_args_list(db).into_iter().skip(1);
        if with_cfg_attr_attribute {
            result.push(meta);
        }
        result.extend(nested);
    }
    result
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
        self.get_by_stub_with_crate(db, stub, || crate_.cloned())
    }

    fn get_by_stub_with_crate(
        &self,
        db: &RoverDb,
        stub: RsStubNode<'_>,
        crate_: impl FnOnce() -> Option<CrateRef>,
    ) -> bool {
        let Some(owner) = stub.payload().as_attribute_owner() else {
            return false;
        };
        if !owner.has_attrs() {
            return false;
        }
        if !N::stub_of(stub.payload()).is_some_and(self.may_have) {
            return false;
        }
        if !owner.has_cfg_attr() {
            return true;
        }
        let meta_items = expand_cfg_attrs_for_crate(db, stub.raw_meta_items(), crate_);
        (self.from_stub_query)(db, &QueryAttributes::new(meta_items))
    }

    pub fn get_by_psi(&self, db: &RoverDb, psi: &PsiNode<N>) -> bool {
        let crate_ = || psi.containing_crate(db).as_not_fake();
        let stub_ref = psi.stub(db);
        if let Some(stub) = stub_ref.as_ref().and_then(attribute_owner_stub) {
            return self.get_by_stub_with_crate(db, stub, crate_);
        }
        let raw_meta_items = RsInnerAttributeOwnerRegistry::raw_meta_items(db, &psi.upcast());
        let meta_items = expand_cfg_attrs_for_crate(db, raw_meta_items, crate_);
        (self.from_psi_query)(db, &QueryAttributes::new(meta_items))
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
        self.meta_items.iter().any(|meta| {
            meta.name(db)
                .is_some_and(|name| names.contains(&name.as_str()))
        })
    }

    /// `#[attribute_name]`
    pub fn has_atom_attribute(&self, db: &RoverDb, attribute_name: &str) -> bool {
        self.attrs_by_name(db, attribute_name)
            .iter()
            .any(|attr| !attr.has_eq(db) && attr.meta_item_args(db).is_none())
    }

    /// `#[attribute_name(arg)]`
    pub fn has_attribute_with_arg(&self, db: &RoverDb, attribute_name: &str, arg: &str) -> bool {
        self.attrs_by_name(db, attribute_name).iter().any(|attr| {
            attr.meta_item_args_list(db)
                .iter()
                .any(|item| is_named(db, item, arg))
        })
    }

    /// `#[attribute_name = "value"]`
    pub fn has_attribute_with_value(
        &self,
        db: &RoverDb,
        attribute_name: &str,
        value: &str,
    ) -> bool {
        self.attrs_by_name(db, attribute_name)
            .iter()
            .any(|attr| attr.value(db).as_deref() == Some(value))
    }

    /// The `arg` of the only `#[attribute_name(arg)]`.
    pub fn get_first_arg_of_singular_attribute(
        &self,
        db: &RoverDb,
        attribute_name: &str,
    ) -> Option<SmolStr> {
        let attr = single(self.attrs_by_name(db, attribute_name))?;
        attr.meta_item_args_list(db).first()?.name(db)
    }

    /// `#[attribute_name(key = "value")]`
    pub fn has_attribute_with_key_value(
        &self,
        db: &RoverDb,
        attribute_name: &str,
        key: &str,
        value: &str,
    ) -> bool {
        self.attrs_by_name(db, attribute_name).iter().any(|attr| {
            attr.meta_item_args_list(db)
                .iter()
                .any(|item| is_named(db, item, key) && item.value(db).as_deref() == Some(value))
        })
    }

    /// The value of the only `#[key = "value"]`.
    pub fn lookup_string_value_for_key(&self, db: &RoverDb, key: &str) -> Option<String> {
        single(
            self.meta_items
                .iter()
                .filter(|meta| is_named(db, *meta, key))
                .filter_map(|meta| meta.value(db)),
        )
    }

    /// `#[lang = "copy"]`
    pub fn lang_attribute(&self, db: &RoverDb) -> Option<String> {
        self.get_string_attributes(db, "lang").into_iter().next()
    }

    pub fn lang_attributes(&self, db: &RoverDb) -> Vec<String> {
        self.get_string_attributes(db, "lang")
    }

    /// `#[derive(Clone)]`, `#[derive(Copy, Clone, Debug)]`, and the `#[derive_const(Clone)]` the
    /// standard library uses for const trait impls
    pub fn derive_attributes(&self, db: &RoverDb) -> Vec<T> {
        self.meta_items
            .iter()
            .filter(|meta| {
                meta.attribute_name(db)
                    .is_some_and(|name| name == "derive" || name == "derive_const")
            })
            .cloned()
            .collect()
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
        self.attrs_by_name(db, attribute_name)
            .iter()
            .filter_map(|attr| attr.value(db))
            .collect()
    }

    /// All attributes named `name`.
    pub fn attrs_by_name(&self, db: &RoverDb, name: &str) -> Vec<T> {
        self.meta_items
            .iter()
            .filter(|meta| is_named(db, *meta, name))
            .cloned()
            .collect()
    }
}

impl QueryAttributes<PsiNode<RsMetaItem>> {
    /// The stability given by the first `#[stable]` or `#[unstable]` attribute.
    pub fn stability(&self, db: &RoverDb) -> Option<RsStability> {
        self.meta_items
            .iter()
            .find_map(|meta| match meta.name(db)?.as_str() {
                "stable" => Some(RsStability::Stable),
                "unstable" => Some(RsStability::Unstable),
                _ => None,
            })
    }
}

/// Creates the [`CfgEvaluator`] for evaluating the `#[cfg()]` attributes of an element.
#[derive(Debug, Clone)]
pub enum LazyCfgEvaluator {
    /// The evaluator of the crate of the element.
    Lazy,
    LazyForCrate(CrateRef),
    NonLazy(CfgEvaluator),
}

/// A [`CfgEvaluator`] created by a [`LazyCfgEvaluator`]: the shared evaluator of a crate or
/// the evaluator of [`LazyCfgEvaluator::NonLazy`].
pub enum CfgEvaluatorRef<'a> {
    Shared(Arc<CfgEvaluator>),
    Borrowed(&'a CfgEvaluator),
}

impl Deref for CfgEvaluatorRef<'_> {
    type Target = CfgEvaluator;

    fn deref(&self) -> &CfgEvaluator {
        match self {
            CfgEvaluatorRef::Shared(evaluator) => evaluator,
            CfgEvaluatorRef::Borrowed(evaluator) => evaluator,
        }
    }
}

impl LazyCfgEvaluator {
    /// The evaluator for `element`, `None` if the element belongs to no real crate.
    pub fn create_evaluator(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
    ) -> Option<CfgEvaluatorRef<'_>> {
        match self {
            LazyCfgEvaluator::Lazy => {
                let crate_ = element.containing_crate(db).as_not_fake()?;
                Some(CfgEvaluatorRef::Shared(CfgEvaluator::for_crate(
                    db, &*crate_,
                )))
            }
            _ => self.create_evaluator_for_stub(db),
        }
    }

    /// The evaluator for an attribute owner stub. The crate of a stub without an element
    /// cannot be found, so [`LazyCfgEvaluator::Lazy`] gives no evaluator.
    fn create_evaluator_for_stub(&self, db: &RoverDb) -> Option<CfgEvaluatorRef<'_>> {
        match self {
            LazyCfgEvaluator::Lazy => None,
            LazyCfgEvaluator::LazyForCrate(crate_) => Some(CfgEvaluatorRef::Shared(
                CfgEvaluator::for_crate(db, &**crate_),
            )),
            LazyCfgEvaluator::NonLazy(evaluator) => Some(CfgEvaluatorRef::Borrowed(evaluator)),
        }
    }
}

/// Whether the element of `node` may have attributes: whether `node`, or its child holding the
/// inner attributes of a function, an impl or a trait, has attribute children. Unparsed lazy
/// nodes may have them.
pub fn may_have_attrs(node: &SyntaxNode) -> bool {
    fn is_attr(kind: RawSyntaxKind) -> bool {
        kind == SyntaxKind::OUTER_ATTR.raw() || kind == SyntaxKind::INNER_ATTR.raw()
    }
    fn child_nodes(green: &GreenNode) -> impl Iterator<Item = &GreenNode> {
        green
            .children()
            .iter()
            .filter_map(|child| child.element.as_node())
    }
    let green = node.green();
    if green.is_unparsed_lazy() {
        return true;
    }
    child_nodes(green).any(|child| {
        let kind = child.kind();
        is_attr(kind)
            || ((kind == SyntaxKind::BLOCK.raw() || kind == SyntaxKind::MEMBERS.raw())
                && (child.is_unparsed_lazy() || child_nodes(child).any(|it| is_attr(it.kind()))))
    })
}

/// Whether `#[cfg()]` and `#[cfg_attr()]` attributes are evaluated, IntelliJ's
/// `org.rust.lang.cfg.attributes` registry key.
const CFG_ATTRIBUTES_ENABLED: bool = true;

fn is_named<T: RsMetaItemPsiOrStub>(db: &RoverDb, meta: &T, name: &str) -> bool {
    meta.name(db).is_some_and(|it| it == name)
}

/// The only item of `items`, `None` if there are none or several.
fn single<T>(items: impl IntoIterator<Item = T>) -> Option<T> {
    let mut items = items.into_iter();
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

/// The first child of `psi` of kind `kind`, taken from the stub tree when `psi` is stub-backed.
fn stub_child_of_kind(
    db: &RoverDb,
    psi: &PsiNode<RsNode>,
    kind: SyntaxKind,
) -> Option<PsiNode<RsNode>> {
    psi.stub_children_of_type::<PsiNode<RsNode>>(db)
        .into_iter()
        .find(|child| child.kind() == kind)
}

/// The stub of `stub` if it is an attribute owner stub.
fn attribute_owner_stub(stub: &StubRef) -> Option<RsStubNode<'_>> {
    RsStubNode::new(stub.tree(), stub.id())
        .filter(|node| node.payload().as_attribute_owner().is_some())
}

/// The attributes of `owner` (read from `stub` if it is an attribute owner stub) after
/// `#[cfg_attr()]` expansion by the evaluator given by `evaluator` when needed.
fn query_attributes_with<O, E>(
    owner: &O,
    db: &RoverDb,
    stub: Option<&StubRef>,
    outer_attrs_only: bool,
    evaluator: impl FnOnce() -> Option<E>,
) -> QueryAttributes<PsiNode<RsMetaItem>>
where
    O: RsDocAndAttributeOwner + ?Sized,
    E: Deref<Target = CfgEvaluator>,
{
    if let Some(stub) = stub
        && let Some(node) = attribute_owner_stub(stub)
    {
        let meta_items = stub_query_attributes(db, node, outer_attrs_only, evaluator);
        return QueryAttributes::new(
            meta_items
                .into_iter()
                .filter_map(|meta| PsiNode::from_stub_tree(stub.file_id(), stub.tree(), meta.id()))
                .collect(),
        );
    }
    let raw_meta_items = if outer_attrs_only {
        owner.raw_outer_meta_items(db)
    } else {
        owner.raw_meta_items(db)
    };
    QueryAttributes::new(expand_cfg_attrs_with(db, raw_meta_items, evaluator))
}

/// The attributes of an attribute owner stub after `#[cfg_attr()]` expansion by the evaluator
/// given by `evaluator` when needed.
fn stub_query_attributes<'a, E: Deref<Target = CfgEvaluator>>(
    db: &RoverDb,
    stub: RsStubNode<'a>,
    outer_attrs_only: bool,
    evaluator: impl FnOnce() -> Option<E>,
) -> Vec<RsStubNode<'a>> {
    let owner = stub.payload().as_attribute_owner();
    if owner.is_some_and(|owner| !owner.has_attrs()) {
        return Vec::new();
    }
    let raw_meta_items = if outer_attrs_only {
        RsInnerAttributeOwnerRegistry::raw_outer_meta_items_stub(stub)
    } else {
        RsInnerAttributeOwnerRegistry::raw_meta_items_stub(stub)
    };
    if owner.is_some_and(|owner| !owner.has_cfg_attr()) {
        return raw_meta_items;
    }
    expand_cfg_attrs_with(db, raw_meta_items, evaluator)
}

/// `raw_meta_items` after `#[cfg_attr()]` expansion for the crate given by `crate_`, unexpanded
/// if there is no real crate.
fn expand_cfg_attrs_for_crate<T: RsMetaItemPsiOrStub>(
    db: &RoverDb,
    raw_meta_items: Vec<T>,
    crate_: impl FnOnce() -> Option<CrateRef>,
) -> Vec<T> {
    expand_cfg_attrs_with(db, raw_meta_items, || {
        crate_().map(|crate_| CfgEvaluator::for_crate(db, &*crate_))
    })
}

/// `raw_meta_items` after `#[cfg_attr()]` expansion by the evaluator given by `evaluator`,
/// unexpanded if there is none.
fn expand_cfg_attrs_with<T: RsMetaItemPsiOrStub, E: Deref<Target = CfgEvaluator>>(
    db: &RoverDb,
    raw_meta_items: Vec<T>,
    evaluator: impl FnOnce() -> Option<E>,
) -> Vec<T> {
    if !CFG_ATTRIBUTES_ENABLED {
        return raw_meta_items;
    }
    match evaluator() {
        Some(evaluator) => evaluator.expand_cfg_attrs(db, raw_meta_items),
        None => raw_meta_items,
    }
}

/// Evaluates the `#[cfg()]` attributes among `raw_meta_items`, expanding `#[cfg_attr()]`
/// first if there may be such attributes.
fn evaluate_cfg_attributes<T: RsMetaItemPsiOrStub + Clone>(
    db: &RoverDb,
    evaluator: &CfgEvaluator,
    raw_meta_items: Vec<T>,
    may_have_cfg_attr: bool,
) -> ThreeValuedLogic {
    let meta_items = if may_have_cfg_attr {
        evaluator.expand_cfg_attrs(db, raw_meta_items)
    } else {
        raw_meta_items
    };
    let cfg_attributes = QueryAttributes::new(meta_items).cfg_attributes(db);
    evaluator.evaluate(db, cfg_attributes.into_iter())
}
