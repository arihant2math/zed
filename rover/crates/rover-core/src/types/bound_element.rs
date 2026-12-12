//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/BoundElement.kt
//!
//! Potentially generic elements together with their generic arguments.

use std::hash::{Hash, Hasher};

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeAlias;

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{RsGenericDeclaration, RsGenericDeclarationExt};
use crate::types::consts::const_::{Const, CtConstParameter};
use crate::types::substitution::{FxIndexMap, SharedMap, Substitution, unordered_map_hash};
use crate::types::ty::ty::{
    Ty, TyTypeParameter, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor,
};

/// A potentially generic PSI element, like `fn make_t<T>() { }`, together with actual type
/// arguments, like `T := i32` ([`BoundElement::subst`]), and associated type values
/// ([`BoundElement::assoc`]).
#[derive(Debug, Clone)]
pub struct BoundElement<E> {
    pub element: E,
    /// Generic bindings, e.g. for a declaration `struct S<T>(T)` used as `S<u8>`, `subst` maps
    /// `T` to `u8`.
    pub subst: Substitution,
    /// Associated type bindings, e.g. for `trait Trait { type Item; }` used as
    /// `Trait<Item=u8>`, `assoc` maps `Item` to `u8`.
    pub assoc: SharedMap<PsiNode<RsTypeAlias>, Ty>,
}

impl<E> BoundElement<E> {
    pub fn new(element: E) -> BoundElement<E> {
        BoundElement::with_subst(element, Substitution::empty())
    }

    pub fn with_subst(element: E, subst: Substitution) -> BoundElement<E> {
        BoundElement {
            element,
            subst,
            assoc: SharedMap::empty(),
        }
    }

    pub fn with_subst_and_assoc(
        element: E,
        subst: Substitution,
        assoc: FxIndexMap<PsiNode<RsTypeAlias>, Ty>,
    ) -> BoundElement<E> {
        BoundElement {
            element,
            subst,
            assoc: SharedMap::from(assoc),
        }
    }

    /// The same bindings for another element.
    pub fn map_element<T>(&self, transform: impl FnOnce(&E) -> T) -> BoundElement<T> {
        BoundElement {
            element: transform(&self.element),
            subst: self.subst.clone(),
            assoc: self.assoc.clone(),
        }
    }

    /// The same bindings with the element narrowed to `T`, if it is one.
    pub fn downcast<T: FromPsiNode>(&self) -> Option<BoundElement<T>>
    where
        E: PsiElement,
    {
        let element = T::from_psi_node(self.element.psi())?;
        Some(BoundElement {
            element,
            subst: self.subst.clone(),
            assoc: self.assoc.clone(),
        })
    }

    /// Whether the elements are the same and the bindings are equivalent, see
    /// [`Ty::is_equivalent_to`].
    pub fn is_equivalent_to<T>(&self, other: &BoundElement<T>) -> bool
    where
        E: PartialEq<T>,
    {
        self.element == other.element
            && self
                .subst
                .zip_type_values(&other.subst)
                .iter()
                .all(|(a, b)| a.is_equivalent_to(Some(b)))
            && self.subst.const_subst == other.subst.const_subst
            && self.assoc.iter().all(|(key, a)| {
                other
                    .assoc
                    .get(key)
                    .is_none_or(|b| a.is_equivalent_to(Some(b)))
            })
    }
}

impl<E: RsGenericDeclaration> BoundElement<E> {
    /// The values of the type parameters of the element in declaration order; unbound
    /// parameters stand for themselves.
    pub fn positional_type_arguments(&self, db: &RoverDb) -> Vec<Ty> {
        self.element
            .type_parameters(db)
            .into_iter()
            .map(|it| {
                self.subst
                    .get_rs_type_parameter(db, &it)
                    .cloned()
                    .unwrap_or_else(|| Ty::from(TyTypeParameter::named(db, &it)))
            })
            .collect()
    }

    /// The values of the const parameters of the element in declaration order; unbound
    /// parameters stand for themselves.
    pub fn positional_const_arguments(&self, db: &RoverDb) -> Vec<Const> {
        self.element
            .const_parameters(db)
            .into_iter()
            .map(|it| {
                self.subst
                    .get_rs_const_parameter(db, &it)
                    .cloned()
                    .unwrap_or_else(|| Const::from(CtConstParameter::new(db, &it)))
            })
            .collect()
    }

    /// The value of the only type parameter of the element, unknown if there isn't exactly one
    /// or it is unbound.
    pub fn single_param_value(&self, db: &RoverDb) -> Ty {
        let type_parameters = self.element.type_parameters(db);
        let value = match type_parameters.as_slice() {
            [it] => self.subst.get_rs_type_parameter(db, it).cloned(),
            _ => None,
        };
        value.unwrap_or_else(Ty::unknown)
    }
}

impl<E: PartialEq> PartialEq for BoundElement<E> {
    fn eq(&self, other: &BoundElement<E>) -> bool {
        self.element == other.element && self.subst == other.subst && self.assoc == other.assoc
    }
}

impl<E: Eq> Eq for BoundElement<E> {}

impl<E: Hash> Hash for BoundElement<E> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.element.hash(state);
        self.subst.hash(state);
        state.write_u64(unordered_map_hash(&self.assoc));
    }
}

impl<E> TypeVisitable for BoundElement<E> {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.assoc.values().any(|it| visitor.visit_ty(it)) || self.subst.visit_values(visitor)
    }
}

impl<E: Clone> TypeFoldable for BoundElement<E> {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> BoundElement<E> {
        BoundElement {
            element: self.element.clone(),
            subst: self.subst.fold_values(folder),
            assoc: self
                .assoc
                .iter()
                .map(|(key, value)| (key.clone(), value.fold_with(folder)))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;

    use rover_syntax::generated::nodes::{RsStructItem, RsTraitItem, RsTypeParameter};

    use super::*;
    use crate::psi::element::AnyRsItemElement;
    use crate::psi::element::test_utils::{add_file, db_with_stubs, first_ast, first_stub};
    use crate::types::substitution::TypeSubstExt;
    use crate::types::ty::ty::{TyInfer, TyKind, TyTypeParameter, TypeFlags, merge_element_flags};

    fn hash_of(value: &impl Hash) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    const TEXT: &str = "trait Tr<T> { type Item; }\nstruct S;\ntype A = bool;\n";

    struct InferToBool;

    impl TypeFolder for InferToBool {
        fn fold_ty(&mut self, ty: Ty) -> Ty {
            match ty.kind() {
                TyKind::Infer(_) => Ty::bool(),
                _ => ty.super_fold_with(self),
            }
        }
    }

    #[test]
    fn bound_elements_compare_by_element_and_bindings() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        let t = TyTypeParameter::named(&db, &first_stub::<RsTypeParameter>(&db, file));
        let subst = [(t.clone(), Ty::char())]
            .into_iter()
            .collect::<FxIndexMap<_, _>>()
            .to_type_subst();

        let stub = BoundElement::with_subst(first_stub::<RsTraitItem>(&db, file), subst.clone());
        let ast = BoundElement::with_subst(first_ast::<RsTraitItem>(&db, file), subst);
        assert_eq!(stub, ast);
        assert_eq!(hash_of(&stub), hash_of(&ast));
        assert_ne!(stub, BoundElement::new(first_ast::<RsTraitItem>(&db, file)));
        assert!(stub.assoc.ptr_eq(&SharedMap::empty()));
        assert!(
            BoundElement::with_subst_and_assoc(stub.element, stub.subst, FxIndexMap::default())
                .assoc
                .ptr_eq(&SharedMap::empty())
        );

        let item = BoundElement::new(AnyRsItemElement::from(first_stub::<RsStructItem>(
            &db, file,
        )));
        let downcast = item.downcast::<PsiNode<RsStructItem>>().unwrap();
        assert_eq!(downcast.element, first_ast::<RsStructItem>(&db, file));
        assert!(item.downcast::<PsiNode<RsTraitItem>>().is_none());
    }

    #[test]
    fn folding_flags_and_equivalence() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        let t = TyTypeParameter::named(&db, &first_stub::<RsTypeParameter>(&db, file));
        let alias = first_stub::<RsTypeAlias>(&db, file);
        let trait_ = first_stub::<RsTraitItem>(&db, file);

        let mut assoc = FxIndexMap::default();
        assoc.insert(alias.clone(), TyInfer::ty_var(None));
        let subst = [(t.clone(), Ty::from(TyTypeParameter::self_()))]
            .into_iter()
            .collect::<FxIndexMap<_, _>>()
            .to_type_subst();
        let bound = BoundElement::with_subst_and_assoc(trait_.clone(), subst.clone(), assoc);
        assert_eq!(
            merge_element_flags(&bound),
            TypeFlags::HAS_TY_INFER | TypeFlags::HAS_TY_TYPE_PARAMETER
        );
        assert!(bound.has_type_flags(TypeFlags::HAS_TY_INFER));

        let folded = bound.fold_with(&mut InferToBool);
        assert_eq!(folded.assoc.get(&alias), Some(&Ty::bool()));
        assert_eq!(
            merge_element_flags(&folded),
            TypeFlags::HAS_TY_TYPE_PARAMETER
        );
        assert_eq!(folded.element, trait_);

        let aliased = Ty::bool().with_alias(BoundElement::new(alias.clone()));
        let mut aliased_assoc = FxIndexMap::default();
        aliased_assoc.insert(alias, aliased);
        let equivalent = BoundElement::with_subst_and_assoc(trait_, subst, aliased_assoc);
        assert_ne!(folded, equivalent);
        assert!(folded.is_equivalent_to(&equivalent));
        assert!(
            !folded.is_equivalent_to(&BoundElement::with_subst(
                folded.element.clone(),
                [(t, Ty::char())]
                    .into_iter()
                    .collect::<FxIndexMap<_, _>>()
                    .to_type_subst(),
            ))
        );
    }
}
