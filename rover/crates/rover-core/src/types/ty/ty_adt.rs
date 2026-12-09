//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyAdt.kt

use rover_db::RoverDb;

use rover_syntax::generated::nodes::{RsConstParameter, RsLifetimeParameter, RsTypeParameter};

use crate::psi::completion_utils::original_or_self;
use crate::psi::element::PsiNode;
use crate::psi::ext::{AnyRsGenericParameter, RsGenericDeclarationExt};
use crate::types::consts::const_::{Const, CtConstParameter};
use crate::types::regions::{ReEarlyBound, Region};
use crate::types::substitution::{FxIndexMap, Substitution};
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyAdt, TyTypeParameter};

type GenericParameters = (
    Vec<PsiNode<RsTypeParameter>>,
    Vec<PsiNode<RsLifetimeParameter>>,
    Vec<PsiNode<RsConstParameter>>,
);

fn generic_parameters(
    db: &RoverDb,
    item: &AnyRsStructOrEnumItemElement,
) -> Vec<AnyRsGenericParameter> {
    match item {
        AnyRsStructOrEnumItemElement::StructItem(it) => {
            it.get_generic_parameters(db, true, true, true)
        }
        AnyRsStructOrEnumItemElement::EnumItem(it) => {
            it.get_generic_parameters(db, true, true, true)
        }
    }
}

fn split_parameters(parameters: Vec<AnyRsGenericParameter>) -> GenericParameters {
    let mut types = Vec::new();
    let mut lifetimes = Vec::new();
    let mut consts = Vec::new();
    for parameter in parameters {
        match parameter {
            AnyRsGenericParameter::TypeParameter(it) => types.push(it),
            AnyRsGenericParameter::LifetimeParameter(it) => lifetimes.push(it),
            AnyRsGenericParameter::ConstParameter(it) => consts.push(it),
        }
    }
    (types, lifetimes, consts)
}

impl TyAdt {
    /// The ADT declared by `struct_` with its own generic parameters as arguments, e.g.
    /// `S<T>` for `struct S<T>`.
    pub fn value_of(db: &RoverDb, struct_: &AnyRsStructOrEnumItemElement) -> TyAdt {
        let (type_parameters, lifetime_parameters, const_parameters) =
            split_parameters(generic_parameters(db, struct_));

        TyAdt {
            item: original_or_self(db, struct_),
            type_arguments: type_parameters
                .iter()
                .map(|it| Ty::from(TyTypeParameter::named(db, it)))
                .collect(),
            region_arguments: lifetime_parameters
                .iter()
                .map(|it| Region::from(ReEarlyBound::new(db, it)))
                .collect(),
            const_arguments: const_parameters
                .iter()
                .map(|it| Const::from(CtConstParameter::new(db, it)))
                .collect(),
            aliased_by: None,
        }
    }

    /// Bindings of the item's generic parameters to the type, region and const arguments.
    /// Missing arguments are bound to unknown values.
    pub fn type_parameter_values(&self, db: &RoverDb) -> Substitution {
        let (type_parameters, lifetime_parameters, const_parameters) =
            split_parameters(generic_parameters(db, &self.item));

        let type_subst = type_parameters
            .iter()
            .enumerate()
            .map(|(i, param)| {
                let value = self
                    .type_arguments
                    .get(i)
                    .cloned()
                    .unwrap_or_else(Ty::unknown);
                (TyTypeParameter::named(db, param), value)
            })
            .collect::<FxIndexMap<_, _>>();
        let region_subst = lifetime_parameters
            .iter()
            .enumerate()
            .map(|(i, param)| {
                let value = self
                    .region_arguments
                    .get(i)
                    .cloned()
                    .unwrap_or(Region::ReUnknown);
                (ReEarlyBound::new(db, param), value)
            })
            .collect::<FxIndexMap<_, _>>();
        let const_subst = const_parameters
            .iter()
            .enumerate()
            .map(|(i, param)| {
                let value = self
                    .const_arguments
                    .get(i)
                    .cloned()
                    .unwrap_or_else(Const::unknown);
                (CtConstParameter::new(db, param), value)
            })
            .collect::<FxIndexMap<_, _>>();
        Substitution::new(type_subst, region_subst, const_subst)
    }
}
