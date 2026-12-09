//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/RsPsiTypeImplUtil.kt

use rover_base::stdext::recursion_guard;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsImplItem, RsStructItem, RsTraitItem, RsTypeAlias, RsTypeParameter,
    RsTypeReference,
};

use crate::psi::element::{AnyRsItemElement, PsiNode};
use crate::psi::ext::{RsAbstractableExt, RsAbstractableOwner, RsGenericDeclarationExt};
use crate::types::infer::TyLowering;
use crate::types::ty::ty::{
    AnyRsStructOrEnumItemElement, Ty, TyAdt, TyProjection, TyTraitObject, TyTypeParameter,
};

/// The declared types of type declaration elements.
pub struct RsPsiTypeImplUtil;

impl RsPsiTypeImplUtil {
    pub fn declared_type_rs_struct_item(db: &RoverDb, psi: &PsiNode<RsStructItem>) -> Ty {
        Ty::from(TyAdt::value_of(
            db,
            &AnyRsStructOrEnumItemElement::from(psi.clone()),
        ))
    }

    pub fn declared_type_rs_enum_item(db: &RoverDb, psi: &PsiNode<RsEnumItem>) -> Ty {
        Ty::from(TyAdt::value_of(
            db,
            &AnyRsStructOrEnumItemElement::from(psi.clone()),
        ))
    }

    pub fn declared_type_rs_trait_item(db: &RoverDb, psi: &PsiNode<RsTraitItem>) -> Ty {
        Ty::from(TyTraitObject::value_of(db, psi))
    }

    pub fn declared_type_rs_type_parameter(db: &RoverDb, psi: &PsiNode<RsTypeParameter>) -> Ty {
        Ty::from(TyTypeParameter::named(db, psi))
    }

    pub fn declared_type_rs_impl_item(_db: &RoverDb, psi: &PsiNode<RsImplItem>) -> Ty {
        Ty::from(TyTypeParameter::self_with_item(AnyRsItemElement::from(
            psi.clone(),
        )))
    }

    pub fn declared_type_rs_type_alias(db: &RoverDb, psi: &PsiNode<RsTypeAlias>) -> Ty {
        if let Some(type_reference) = psi.type_reference(db) {
            return type_with_recursion_guard(db, &type_reference);
        }
        match psi.owner(db) {
            RsAbstractableOwner::Free => Ty::unknown(),
            RsAbstractableOwner::Trait(_) => {
                Ty::from(TyProjection::value_of(db, psi.with_default_subst(db)))
            }
            RsAbstractableOwner::Impl { .. } => Ty::unknown(),
            RsAbstractableOwner::Foreign => Ty::unknown(),
        }
    }
}

fn type_with_recursion_guard(db: &RoverDb, type_reference: &PsiNode<RsTypeReference>) -> Ty {
    recursion_guard(type_reference.clone(), || {
        TyLowering::lower_type_reference(db, type_reference)
    })
    .unwrap_or_else(Ty::unknown)
}
