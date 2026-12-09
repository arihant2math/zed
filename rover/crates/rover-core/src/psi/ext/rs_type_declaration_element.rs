//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeDeclarationElement.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsImplItem, RsStructItem, RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter,
};

use crate::psi::element::{PsiNode, RsElement};
use crate::types::ty::Ty;

/// An element that defines a type and thus lives in the types namespace: structs, enums, type
/// aliases and type parameters, but also traits (a bare trait denotes a trait object type) and
/// impls (they declare the type of `Self`).
pub trait RsTypeDeclarationElement: RsElement {
    fn declared_type(&self, db: &RoverDb) -> Ty;
}

any_rs_enum! {
    $ dispatch_type_declaration_element;
    /// An IntelliJ-Rust `RsTypeDeclarationElement`.
    AnyRsTypeDeclarationElement {
        TypeParameter(RsTypeParameter) = TYPE_PARAMETER,
        StructItem(RsStructItem) = STRUCT_ITEM,
        EnumItem(RsEnumItem) = ENUM_ITEM,
        TraitItem(RsTraitItem) = TRAIT_ITEM,
        ImplItem(RsImplItem) = IMPL_ITEM,
        TraitAlias(RsTraitAlias) = TRAIT_ALIAS,
        TypeAlias(RsTypeAlias) = TYPE_ALIAS,
    }
}

macro_rules! type_declaration_elements {
    ($($node:ty),+ $(,)?) => {
        $(
            impl RsTypeDeclarationElement for PsiNode<$node> {
                fn declared_type(&self, db: &RoverDb) -> Ty {
                    todo!()
                }
            }
        )+
    };
}

type_declaration_elements!(
    RsTypeParameter,
    RsStructItem,
    RsEnumItem,
    RsTraitItem,
    RsImplItem,
    RsTraitAlias,
    RsTypeAlias,
);

impl RsTypeDeclarationElement for AnyRsTypeDeclarationElement {
    fn declared_type(&self, db: &RoverDb) -> Ty {
        dispatch_type_declaration_element!(self, |it| it.declared_type(db))
    }
}
