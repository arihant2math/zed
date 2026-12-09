//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/Substitution.kt
//!
//! Substitutions: bindings of type, lifetime and const parameters to their actual values.

use std::hash::{BuildHasher, Hash, Hasher};
use std::ops::Add;
use std::sync::LazyLock;

use indexmap::IndexMap;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstParameter, RsLifetimeParameter, RsTypeParameter};
use rustc_hash::FxBuildHasher;
use triomphe::Arc;

use crate::psi::element::PsiNode;
use crate::types::consts::const_::{Const, CtConstParameter};
use crate::types::infer::fold::*;
use crate::types::regions::region::{ReEarlyBound, Region};
use crate::types::ty::ty::{
    Kind, Ty, TyTypeParameter, TypeFlags, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor,
    merge_flags,
};

pub type FxIndexMap<K, V> = IndexMap<K, V, FxBuildHasher>;

/// Bindings of generic parameters to actual arguments, e.g. `T := i32` for `S<i32>` where
/// `struct S<T>`. The maps are immutable and shared, so cloning a substitution is cheap.
///
/// Only the type bindings take part in equality and hashing.
#[derive(Debug, Clone)]
pub struct Substitution {
    pub type_subst: Arc<FxIndexMap<TyTypeParameter, Ty>>,
    pub region_subst: Arc<FxIndexMap<ReEarlyBound, Region>>,
    pub const_subst: Arc<FxIndexMap<CtConstParameter, Const>>,
}

pub static EMPTY_SUBSTITUTION: LazyLock<Substitution> = LazyLock::new(|| Substitution {
    type_subst: Arc::new(FxIndexMap::default()),
    region_subst: Arc::new(FxIndexMap::default()),
    const_subst: Arc::new(FxIndexMap::default()),
});

impl Substitution {
    pub fn new(
        type_subst: FxIndexMap<TyTypeParameter, Ty>,
        region_subst: FxIndexMap<ReEarlyBound, Region>,
        const_subst: FxIndexMap<CtConstParameter, Const>,
    ) -> Substitution {
        Substitution {
            type_subst: share(type_subst, &EMPTY_SUBSTITUTION.type_subst),
            region_subst: share(region_subst, &EMPTY_SUBSTITUTION.region_subst),
            const_subst: share(const_subst, &EMPTY_SUBSTITUTION.const_subst),
        }
    }

    pub fn empty() -> Substitution {
        EMPTY_SUBSTITUTION.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.type_subst.is_empty() && self.region_subst.is_empty() && self.const_subst.is_empty()
    }

    pub fn types(&self) -> indexmap::map::Values<'_, TyTypeParameter, Ty> {
        self.type_subst.values()
    }

    pub fn regions(&self) -> indexmap::map::Values<'_, ReEarlyBound, Region> {
        self.region_subst.values()
    }

    pub fn consts(&self) -> indexmap::map::Values<'_, CtConstParameter, Const> {
        self.const_subst.values()
    }

    /// All the values: types, then regions, then consts.
    pub fn kinds(&self) -> impl Iterator<Item = &dyn Kind> + '_ {
        self.types()
            .map(|it| it as &dyn Kind)
            .chain(self.regions().map(|it| it as &dyn Kind))
            .chain(self.consts().map(|it| it as &dyn Kind))
    }

    /// The merged flags of all the values (IntelliJ-Rust `mergeFlags(subst.kinds)`).
    pub fn flags(&self) -> TypeFlags {
        merge_flags(self.types()) | merge_flags(self.regions()) | merge_flags(self.consts())
    }

    pub fn get_ty_type_parameter(&self, key: &TyTypeParameter) -> Option<&Ty> {
        self.type_subst.get(key)
    }

    pub fn get_rs_type_parameter(
        &self,
        db: &RoverDb,
        psi: &PsiNode<RsTypeParameter>,
    ) -> Option<&Ty> {
        self.type_subst.get(&TyTypeParameter::named(db, psi))
    }

    pub fn get_re_early_bound(&self, key: &ReEarlyBound) -> Option<&Region> {
        self.region_subst.get(key)
    }

    pub fn get_rs_lifetime_parameter(
        &self,
        db: &RoverDb,
        psi: &PsiNode<RsLifetimeParameter>,
    ) -> Option<&Region> {
        self.region_subst.get(&ReEarlyBound::new(db, psi))
    }

    pub fn get_ct_const_parameter(&self, key: &CtConstParameter) -> Option<&Const> {
        self.const_subst.get(key)
    }

    pub fn get_rs_const_parameter(
        &self,
        db: &RoverDb,
        psi: &PsiNode<RsConstParameter>,
    ) -> Option<&Const> {
        self.const_subst.get(&CtConstParameter::new(db, psi))
    }

    /// The bound type parameter rendered as `name`.
    pub fn type_parameter_by_name(&self, db: &RoverDb, name: &str) -> Option<&TyTypeParameter> {
        self.type_subst
            .keys()
            .find(|it| it.name(db).as_deref().unwrap_or("<anonymous>") == name)
    }

    /// This substitution with `map` applied to all its values.
    pub fn substitute_in_values(&self, map: &Substitution) -> Substitution {
        Substitution::new(
            self.type_subst
                .iter()
                .map(|(key, value)| (key.clone(), value.substitute(map)))
                .collect(),
            self.region_subst
                .iter()
                .map(|(key, value)| (key.clone(), value.substitute(map)))
                .collect(),
            self.const_subst
                .iter()
                .map(|(key, value)| (key.clone(), value.substitute(map)))
                .collect(),
        )
    }

    pub fn fold_values<F: TypeFolder>(&self, folder: &mut F) -> Substitution {
        Substitution::new(
            self.type_subst
                .iter()
                .map(|(key, value)| (key.clone(), value.fold_with(folder)))
                .collect(),
            self.region_subst
                .iter()
                .map(|(key, value)| (key.clone(), value.fold_with(folder)))
                .collect(),
            self.const_subst
                .iter()
                .map(|(key, value)| (key.clone(), value.fold_with(folder)))
                .collect(),
        )
    }

    pub fn visit_values<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.types().any(|it| it.visit_with(visitor))
            || self.regions().any(|it| it.visit_with(visitor))
            || self.consts().any(|it| it.visit_with(visitor))
    }

    /// Pairs of type values bound to the same parameter in both substitutions.
    pub fn zip_type_values(&self, other: &Substitution) -> Vec<(Ty, Ty)> {
        zip_values(&self.type_subst, &other.type_subst)
    }

    /// Pairs of const values bound to the same parameter in both substitutions.
    pub fn zip_const_values(&self, other: &Substitution) -> Vec<(Const, Const)> {
        zip_values(&self.const_subst, &other.const_subst)
    }

    pub fn map_type_keys(
        &self,
        mut transform: impl FnMut(&TyTypeParameter, &Ty) -> TyTypeParameter,
    ) -> Substitution {
        Substitution {
            type_subst: Arc::new(
                self.type_subst
                    .iter()
                    .map(|(key, value)| (transform(key, value), value.clone()))
                    .collect(),
            ),
            ..self.clone()
        }
    }

    pub fn map_type_values(
        &self,
        mut transform: impl FnMut(&TyTypeParameter, &Ty) -> Ty,
    ) -> Substitution {
        Substitution {
            type_subst: Arc::new(
                self.type_subst
                    .iter()
                    .map(|(key, value)| (key.clone(), transform(key, value)))
                    .collect(),
            ),
            ..self.clone()
        }
    }

    pub fn map_const_keys(
        &self,
        mut transform: impl FnMut(&CtConstParameter, &Const) -> CtConstParameter,
    ) -> Substitution {
        Substitution {
            const_subst: Arc::new(
                self.const_subst
                    .iter()
                    .map(|(key, value)| (transform(key, value), value.clone()))
                    .collect(),
            ),
            ..self.clone()
        }
    }

    pub fn map_const_values(
        &self,
        mut transform: impl FnMut(&CtConstParameter, &Const) -> Const,
    ) -> Substitution {
        Substitution {
            const_subst: Arc::new(
                self.const_subst
                    .iter()
                    .map(|(key, value)| (key.clone(), transform(key, value)))
                    .collect(),
            ),
            ..self.clone()
        }
    }
}

fn share<K, V>(map: FxIndexMap<K, V>, empty: &Arc<FxIndexMap<K, V>>) -> Arc<FxIndexMap<K, V>> {
    if map.is_empty() {
        empty.clone()
    } else {
        Arc::new(map)
    }
}

fn zip_values<K: Hash + Eq, V: Clone>(
    map1: &FxIndexMap<K, V>,
    map2: &FxIndexMap<K, V>,
) -> Vec<(V, V)> {
    map1.iter()
        .filter_map(|(key, v1)| map2.get(key).map(|v2| (v1.clone(), v2.clone())))
        .collect()
}

fn merge_maps<K: Hash + Eq + Clone, V: Clone>(
    map1: &Arc<FxIndexMap<K, V>>,
    map2: &Arc<FxIndexMap<K, V>>,
) -> Arc<FxIndexMap<K, V>> {
    if map1.is_empty() {
        map2.clone()
    } else if map2.is_empty() {
        map1.clone()
    } else {
        let mut merged =
            FxIndexMap::with_capacity_and_hasher(map1.len() + map2.len(), FxBuildHasher);
        merged.extend(map1.iter().map(|(k, v)| (k.clone(), v.clone())));
        merged.extend(map2.iter().map(|(k, v)| (k.clone(), v.clone())));
        Arc::new(merged)
    }
}

impl Default for Substitution {
    fn default() -> Substitution {
        Substitution::empty()
    }
}

/// The union of both substitutions; bindings of `other` win.
impl Add<&Substitution> for &Substitution {
    type Output = Substitution;

    fn add(self, other: &Substitution) -> Substitution {
        Substitution {
            type_subst: merge_maps(&self.type_subst, &other.type_subst),
            region_subst: merge_maps(&self.region_subst, &other.region_subst),
            const_subst: merge_maps(&self.const_subst, &other.const_subst),
        }
    }
}

impl Add for Substitution {
    type Output = Substitution;

    fn add(self, other: Substitution) -> Substitution {
        &self + &other
    }
}

impl PartialEq for Substitution {
    fn eq(&self, other: &Substitution) -> bool {
        Arc::ptr_eq(&self.type_subst, &other.type_subst) || self.type_subst == other.type_subst
    }
}

impl Eq for Substitution {}

impl Hash for Substitution {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(unordered_map_hash(&self.type_subst));
    }
}

/// An order-independent hash of a map, consistent with the order-independent map equality.
pub(crate) fn unordered_map_hash<K: Hash, V: Hash>(map: &FxIndexMap<K, V>) -> u64 {
    map.iter()
        .map(|entry| FxBuildHasher.hash_one(entry))
        .fold(map.len() as u64, u64::wrapping_add)
}

impl TypeVisitable for Substitution {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.visit_values(visitor)
    }
}

impl TypeFoldable for Substitution {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Substitution {
        self.fold_values(folder)
    }
}

pub trait TypeSubstExt {
    fn to_type_subst(self) -> Substitution;
}

impl TypeSubstExt for FxIndexMap<TyTypeParameter, Ty> {
    fn to_type_subst(self) -> Substitution {
        Substitution::new(self, FxIndexMap::default(), FxIndexMap::default())
    }
}

pub trait ConstSubstExt {
    fn to_const_subst(self) -> Substitution;
}

impl ConstSubstExt for FxIndexMap<CtConstParameter, Const> {
    fn to_const_subst(self) -> Substitution {
        Substitution::new(FxIndexMap::default(), FxIndexMap::default(), self)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;

    use rover_syntax::generated::nodes::{RsConstParameter, RsLifetimeParameter, RsTypeParameter};

    use super::*;
    use crate::psi::element::test_utils::{add_file, db_with_stubs, first_ast, first_stub};
    use crate::types::ty::ty::{
        Mutability, TyInfer, TyInteger, TyKind, TyReference, TypeParameter,
    };

    fn hash_of(value: &impl Hash) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    struct Params {
        db: RoverDb,
        t: TyTypeParameter,
        u: TyTypeParameter,
        a: ReEarlyBound,
        n: CtConstParameter,
    }

    fn params() -> Params {
        let db = db_with_stubs();
        let file = add_file(
            &db,
            "/main.rs",
            "struct S<'a, T, U, const N: usize>(&'a T, U);\n",
        );
        let tree = db.rust_syntax(file).unwrap();
        let mut type_params = tree
            .descendants()
            .filter_map(<RsTypeParameter as rover_syntax::ast_traits::AstNode>::cast)
            .map(PsiNode::new);
        let t = TyTypeParameter::named(&db, &type_params.next().unwrap());
        let u = TyTypeParameter::named(&db, &type_params.next().unwrap());
        let a = ReEarlyBound::new(&db, &first_stub::<RsLifetimeParameter>(&db, file));
        let n = CtConstParameter::new(&db, &first_ast::<RsConstParameter>(&db, file));
        Params { db, t, u, a, n }
    }

    fn type_subst(entries: &[(&TyTypeParameter, Ty)]) -> Substitution {
        entries
            .iter()
            .map(|(k, v)| ((*k).clone(), v.clone()))
            .collect::<FxIndexMap<_, _>>()
            .to_type_subst()
    }

    #[test]
    fn empty_substitutions_share_maps() {
        let a = Substitution::empty();
        let b = Substitution::new(
            FxIndexMap::default(),
            FxIndexMap::default(),
            FxIndexMap::default(),
        );
        assert!(a.is_empty());
        assert!(Arc::ptr_eq(&a.type_subst, &b.type_subst));
        assert_eq!(a, b);
        assert_eq!(a.flags(), TypeFlags::empty());
    }

    #[test]
    fn equality_only_considers_types() {
        let p = params();
        let mut regions = FxIndexMap::default();
        regions.insert(p.a.clone(), Region::ReStatic);
        let with_region = Substitution::new(
            [(p.t.clone(), Ty::bool())].into_iter().collect(),
            regions,
            FxIndexMap::default(),
        );
        let without_region = type_subst(&[(&p.t, Ty::bool())]);
        assert_eq!(with_region, without_region);
        assert_eq!(hash_of(&with_region), hash_of(&without_region));

        let ab = type_subst(&[(&p.t, Ty::bool()), (&p.u, Ty::char())]);
        let ba = type_subst(&[(&p.u, Ty::char()), (&p.t, Ty::bool())]);
        assert_eq!(ab, ba);
        assert_eq!(hash_of(&ab), hash_of(&ba));
        assert_ne!(ab, type_subst(&[(&p.t, Ty::bool()), (&p.u, Ty::str())]));
    }

    #[test]
    fn lookups_and_merging() {
        let p = params();
        let first = type_subst(&[(&p.t, Ty::bool())]);
        let mut consts = FxIndexMap::default();
        consts.insert(p.n.clone(), Const::unknown());
        let second = Substitution::new(
            [(p.t.clone(), Ty::char()), (p.u.clone(), Ty::str())]
                .into_iter()
                .collect(),
            FxIndexMap::default(),
            consts,
        );

        let merged = &first + &second;
        assert_eq!(merged.get_ty_type_parameter(&p.t), Some(&Ty::char()));
        assert_eq!(merged.get_ty_type_parameter(&p.u), Some(&Ty::str()));
        assert_eq!(merged.get_ct_const_parameter(&p.n), Some(&Const::unknown()));
        assert!(merged.get_re_early_bound(&p.a).is_none());
        let TypeParameter::Named(t_psi) = &p.t.parameter else {
            panic!()
        };
        assert_eq!(
            merged.get_rs_type_parameter(&p.db, t_psi),
            Some(&Ty::char())
        );
        assert!(Arc::ptr_eq(
            &(&Substitution::empty() + &first).type_subst,
            &first.type_subst
        ));

        assert_eq!(
            first.zip_type_values(&second),
            vec![(Ty::bool(), Ty::char())]
        );
        let mapped = second
            .map_type_values(|_, ty| Ty::from(TyReference::new(ty.clone(), Mutability::Mutable)));
        assert_eq!(
            mapped.get_ty_type_parameter(&p.u),
            Some(&Ty::from(TyReference::new(Ty::str(), Mutability::Mutable)))
        );
        assert_eq!(mapped.const_subst, second.const_subst);
        let renamed = first.map_type_keys(|_, _| p.u.clone());
        assert_eq!(renamed.get_ty_type_parameter(&p.u), Some(&Ty::bool()));
    }

    struct InferToI32;

    impl TypeFolder for InferToI32 {
        fn fold_ty(&mut self, ty: Ty) -> Ty {
            match ty.kind() {
                TyKind::Infer(_) => Ty::integer(TyInteger::I32),
                _ => ty.super_fold_with(self),
            }
        }
    }

    #[test]
    fn folding_and_flags() {
        let p = params();
        let subst = type_subst(&[
            (&p.t, TyInfer::ty_var(None)),
            (&p.u, Ty::from(TyTypeParameter::self_())),
        ]);
        assert_eq!(
            subst.flags(),
            TypeFlags::HAS_TY_INFER | TypeFlags::HAS_TY_TYPE_PARAMETER
        );
        assert!(subst.has_type_flags(TypeFlags::HAS_TY_INFER));

        let folded = subst.fold_with(&mut InferToI32);
        assert_eq!(
            folded.get_ty_type_parameter(&p.t),
            Some(&Ty::integer(TyInteger::I32))
        );
        assert_eq!(folded.flags(), TypeFlags::HAS_TY_TYPE_PARAMETER);
        assert!(!folded.has_type_flags(TypeFlags::HAS_TY_INFER));
        assert_eq!(folded.types().count(), 2);
    }
}
