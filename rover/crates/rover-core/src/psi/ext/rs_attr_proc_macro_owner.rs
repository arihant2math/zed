//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsAttrProcMacroOwner.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsExternCrateItem, RsForeignModItem, RsFunction, RsImplItem, RsMacro,
    RsMacro2, RsMacroCall, RsMetaItem, RsModItem, RsStructItem, RsTraitAlias, RsTraitItem,
    RsTypeAlias, RsUseItem,
};

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{RsDocAndAttributeOwner, RsDocAndAttributeOwnerExt, RsOuterAttributeOwner};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::resolve2::facade_resolve::{AttrProcMacroOwnerPsi, is_failed_attr_macro_call};
use crate::stubs::stub_implementations::RsStubPayload;

/// An element that can hold attribute or derive procedural macro attributes, see
/// `RsAttrProcMacroOwnerStub` for the stub side.
pub trait RsAttrProcMacroOwner: RsOuterAttributeOwner {
    /// The attribute macro call or the derives of the element, see [`ProcMacroAttribute`].
    fn proc_macro_attribute(
        &self,
        db: &RoverDb,
    ) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
        get_proc_macro_attribute(db, &self.psi(), false)
    }

    /// Like [`RsAttrProcMacroOwner::proc_macro_attribute`], with derive macros included.
    fn proc_macro_attribute_with_derives(
        &self,
        db: &RoverDb,
    ) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
        get_proc_macro_attribute(db, &self.psi(), true)
    }
}

fn get_proc_macro_attribute(
    db: &RoverDb,
    owner: &PsiNode<RsNode>,
    with_derives: bool,
) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
    let owner = AnyRsAttrProcMacroOwner::from_psi_node(owner.clone())?;
    let stub = owner.attribute_stub(db);
    let stub = stub
        .as_ref()
        .and_then(|stub| stub.payload::<RsStubPayload>())
        .and_then(RsStubPayload::as_attribute_owner);
    ProcMacroAttribute::get_proc_macro_attribute(db, &owner, stub, None, with_derives, false)
}

/// Like [`RsAttrProcMacroOwner::proc_macro_attribute`] (with derive macros included if
/// `with_derives`), but without the attribute macro if its expansion failed and the item is
/// kept unexpanded, as if its attribute macros were identity ones: then only its derives.
pub fn proc_macro_attribute_after_expansion(
    db: &RoverDb,
    owner: &AnyRsAttrProcMacroOwner,
    with_derives: bool,
) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
    let attribute = get_proc_macro_attribute(db, &owner.psi(), with_derives);
    if !matches!(attribute, Some(ProcMacroAttribute::Attr { .. }))
        || !is_failed_attr_macro_call(db, owner)
    {
        return attribute;
    }
    let stub = owner.attribute_stub(db);
    let stub = stub
        .as_ref()
        .and_then(|stub| stub.payload::<RsStubPayload>())
        .and_then(RsStubPayload::as_attribute_owner);
    ProcMacroAttribute::get_proc_macro_attribute_without_resolve(
        db,
        &AttrProcMacroOwnerPsi(owner),
        stub,
        None,
        with_derives,
        None,
        false,
    )
    .into_iter()
    .find(|it| matches!(it, ProcMacroAttribute::Derive { .. }))
}

/// Whether `owner` has an attribute procedural macro call that is expanded: its item exists
/// only in the expansion.
pub(crate) fn has_expanded_attr_macro(
    db: &RoverDb,
    owner: &AnyRsAttrProcMacroOwner,
    attribute: Option<&ProcMacroAttribute<PsiNode<RsMetaItem>>>,
) -> bool {
    matches!(attribute, Some(ProcMacroAttribute::Attr { .. }))
        && !is_failed_attr_macro_call(db, owner)
}

any_rs_enum! {
    /// An IntelliJ-Rust `RsAttrProcMacroOwner`.
    AnyRsAttrProcMacroOwner {
        Function(RsFunction) = FUNCTION,
        Constant(RsConstant) = CONSTANT,
        UseItem(RsUseItem) = USE_ITEM,
        ExternCrateItem(RsExternCrateItem) = EXTERN_CRATE_ITEM,
        ModItem(RsModItem) = MOD_ITEM,
        ForeignModItem(RsForeignModItem) = FOREIGN_MOD_ITEM,
        StructItem(RsStructItem) = STRUCT_ITEM,
        EnumItem(RsEnumItem) = ENUM_ITEM,
        TraitItem(RsTraitItem) = TRAIT_ITEM,
        ImplItem(RsImplItem) = IMPL_ITEM,
        TraitAlias(RsTraitAlias) = TRAIT_ALIAS,
        TypeAlias(RsTypeAlias) = TYPE_ALIAS,
        Macro(RsMacro) = MACRO,
        Macro2(RsMacro2) = MACRO_2,
        MacroCall(RsMacroCall) = MACRO_CALL,
    }
}

macro_rules! attr_proc_macro_owners {
    ($($node:ty),+ $(,)?) => {
        $(impl RsAttrProcMacroOwner for PsiNode<$node> {})+
    };
}

attr_proc_macro_owners!(
    RsFunction,
    RsConstant,
    RsUseItem,
    RsExternCrateItem,
    RsModItem,
    RsForeignModItem,
    RsStructItem,
    RsEnumItem,
    RsTraitItem,
    RsImplItem,
    RsTraitAlias,
    RsTypeAlias,
    RsMacro,
    RsMacro2,
    RsMacroCall,
);

impl RsDocAndAttributeOwner for AnyRsAttrProcMacroOwner {}

impl RsOuterAttributeOwner for AnyRsAttrProcMacroOwner {}

impl RsAttrProcMacroOwner for AnyRsAttrProcMacroOwner {}
