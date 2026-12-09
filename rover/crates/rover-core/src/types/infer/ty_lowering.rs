//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/TyLowering.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsLifetime, RsPath, RsTypeReference};
use rustc_hash::FxHashMap;

use crate::psi::element::{AnyRsElement, PsiNode, RsElement};
use crate::psi::ext::{
    AnyRsGenericDeclaration, AnyRsGenericParameter, AnyRsTypeDeclarationElement,
};
use crate::resolve::RsPathResolveResult;
use crate::types::bound_element::BoundElement;
use crate::types::regions::region::Region;
use crate::types::substitution::Substitution;
use crate::types::ty::{Ty, TypeFoldable};
use crate::utils::evaluation::PathExprResolver;

/// Lowers [`RsTypeReference`] to [`Ty`].
///
/// Prefer using `raw_type`/`norm_type` of `types::extensions`.
pub struct TyLowering<'db> {
    db: &'db RoverDb,
    resolved_nested_paths: FxHashMap<PsiNode<RsPath>, Vec<RsPathResolveResult<AnyRsElement>>>,
    declared_type_cache: FxHashMap<AnyRsTypeDeclarationElement, Ty>,
    generic_parameters_cache: FxHashMap<AnyRsGenericDeclaration, Vec<AnyRsGenericParameter>>,
}

impl<'db> TyLowering<'db> {
    fn new(
        db: &'db RoverDb,
        given_resolved_nested_paths: FxHashMap<
            PsiNode<RsPath>,
            Vec<RsPathResolveResult<AnyRsElement>>,
        >,
    ) -> TyLowering<'db> {
        TyLowering {
            db,
            resolved_nested_paths: given_resolved_nested_paths,
            declared_type_cache: FxHashMap::default(),
            generic_parameters_cache: FxHashMap::default(),
        }
    }

    // Keep in sync with TyFingerprint-create
    fn lower_ty(
        &mut self,
        type_: &PsiNode<RsTypeReference>,
        default_trait_object_region: Option<Region>,
    ) -> Ty {
        todo!()
    }

    fn raw_multi_resolve_path(
        &mut self,
        path: &PsiNode<RsPath>,
    ) -> Vec<RsPathResolveResult<AnyRsElement>> {
        todo!()
    }

    fn instantiate_path_generics<T: RsElement + Clone>(
        &mut self,
        path: &PsiNode<RsPath>,
        element: T,
        subst: &Substitution,
        resolver: &PathExprResolver,
        with_assoc: bool,
    ) -> BoundElement<T> {
        todo!()
    }

    pub fn lower_type_reference(db: &RoverDb, type_: &PsiNode<RsTypeReference>) -> Ty {
        todo!()
    }

    pub fn lower_path_generics<T: RsElement + Clone>(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        element: T,
        subst: &Substitution,
        resolver: &PathExprResolver,
        resolved_nested_paths: FxHashMap<PsiNode<RsPath>, Vec<RsPathResolveResult<AnyRsElement>>>,
    ) -> BoundElement<T> {
        todo!()
    }
}

pub trait TyLoweringExt {
    /// The region a lifetime refers to: `'static`, a lifetime parameter, or unknown.
    fn resolve(&self, db: &RoverDb) -> Region;
}

impl TyLoweringExt for PsiNode<RsLifetime> {
    fn resolve(&self, db: &RoverDb) -> Region {
        todo!()
    }
}

impl TyLoweringExt for Option<PsiNode<RsLifetime>> {
    fn resolve(&self, db: &RoverDb) -> Region {
        match self {
            Some(lifetime) => lifetime.resolve(db),
            None => Region::ReUnknown,
        }
    }
}

fn substitute_with_trait_object_region<T: TypeFoldable>(
    value: &T,
    subst: &Substitution,
    default_trait_object_region: Region,
) -> T {
    todo!()
}
