//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/NeedsDrop.kt

use rover_syntax::generated::nodes::RsEnumItem;
use rustc_hash::FxHashMap;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::AnyRsFieldsOwner;
use crate::resolve::ImplLookup;
use crate::types::substitution::Substitution;
use crate::types::ty::{Ty, TyAdt, TyTuple};
use crate::utils::evaluation::ThreeValuedLogic;

pub trait NeedsDropExt {
    // TODO Param, Placeholder, Infer, Generators, Closures
    fn needs_drop(&self, ty: &Ty, rs_element: &AnyRsElement) -> ThreeValuedLogic;
}

impl NeedsDropExt for ImplLookup<'_> {
    fn needs_drop(&self, ty: &Ty, rs_element: &AnyRsElement) -> ThreeValuedLogic {
        todo!()
    }
}

struct NeedsDropCheck<'a, 'db> {
    impl_lookup: &'a ImplLookup<'db>,
    recursion_limit: usize,
    needs_drop_cache: FxHashMap<Ty, ThreeValuedLogic>,
}

impl<'a, 'db> NeedsDropCheck<'a, 'db> {
    fn new(impl_lookup: &'a ImplLookup<'db>, recursion_limit: usize) -> NeedsDropCheck<'a, 'db> {
        NeedsDropCheck {
            impl_lookup,
            recursion_limit,
            needs_drop_cache: FxHashMap::default(),
        }
    }

    fn needs_drop(&mut self, ty: &Ty, depth: usize) -> ThreeValuedLogic {
        todo!()
    }

    fn needs_drop_raw(&mut self, ty: &Ty, depth: usize) -> ThreeValuedLogic {
        todo!()
    }

    fn check_adt(&mut self, ty: &TyAdt, depth: usize) -> ThreeValuedLogic {
        todo!()
    }

    fn check_tuple(&mut self, ty: &TyTuple, depth: usize) -> ThreeValuedLogic {
        todo!()
    }

    fn check_enum(
        &mut self,
        enum_: &PsiNode<RsEnumItem>,
        substitution: &Substitution,
        depth: usize,
    ) -> ThreeValuedLogic {
        todo!()
    }

    fn check_adt_fields(
        &mut self,
        fields_owner: &AnyRsFieldsOwner,
        substitution: &Substitution,
        depth: usize,
    ) -> ThreeValuedLogic {
        todo!()
    }
}
