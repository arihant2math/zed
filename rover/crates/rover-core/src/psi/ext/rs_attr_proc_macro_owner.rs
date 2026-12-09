//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsAttrProcMacroOwner.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsExternCrateItem, RsForeignModItem, RsFunction, RsImplItem, RsMacro,
    RsMacro2, RsMacroCall, RsMetaItem, RsModItem, RsStructItem, RsTraitAlias, RsTraitItem,
    RsTypeAlias, RsUseItem,
};

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsDocAndAttributeOwner, RsOuterAttributeOwner};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;

/// An element that can hold attribute or derive procedural macro attributes, see
/// `RsAttrProcMacroOwnerStub` for the stub side.
pub trait RsAttrProcMacroOwner: RsOuterAttributeOwner {
    /// The attribute macro call or the derives of the element, see [`ProcMacroAttribute`].
    fn proc_macro_attribute(
        &self,
        db: &RoverDb,
    ) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
        todo!()
    }

    /// Like [`RsAttrProcMacroOwner::proc_macro_attribute`], with derive macros included.
    fn proc_macro_attribute_with_derives(
        &self,
        db: &RoverDb,
    ) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
        todo!()
    }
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
