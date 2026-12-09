//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeDeclarationElement.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsImplItem, RsStructItem, RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter,
};

use crate::psi::element::{PsiNode, RsElement};
use crate::types::RsPsiTypeImplUtil;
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
    ($($node:ty => |$db:ident, $it:ident| $declared_type:expr),+ $(,)?) => {
        $(
            impl RsTypeDeclarationElement for PsiNode<$node> {
                fn declared_type(&self, $db: &RoverDb) -> Ty {
                    let $it = self;
                    $declared_type
                }
            }
        )+
    };
}

type_declaration_elements!(
    RsTypeParameter => |db, it| RsPsiTypeImplUtil::declared_type_rs_type_parameter(db, it),
    RsStructItem => |db, it| RsPsiTypeImplUtil::declared_type_rs_struct_item(db, it),
    RsEnumItem => |db, it| RsPsiTypeImplUtil::declared_type_rs_enum_item(db, it),
    RsTraitItem => |db, it| RsPsiTypeImplUtil::declared_type_rs_trait_item(db, it),
    RsImplItem => |db, it| RsPsiTypeImplUtil::declared_type_rs_impl_item(db, it),
    RsTypeAlias => |db, it| RsPsiTypeImplUtil::declared_type_rs_type_alias(db, it),
    RsTraitAlias => |_db, _it| Ty::unknown(),
);

impl RsTypeDeclarationElement for AnyRsTypeDeclarationElement {
    fn declared_type(&self, db: &RoverDb) -> Ty {
        dispatch_type_declaration_element!(self, |it| it.declared_type(db))
    }
}
