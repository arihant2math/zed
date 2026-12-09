//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/Extensions.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_db::cache::CacheNs;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsExpr, RsPat, RsPatBinding, RsPatField, RsStructLiteralField, RsTypeReference,
};

use crate::dfa::borrowck::BorrowCheckResult;
use crate::dfa::liveness::Liveness;
use crate::dfa::{Cmt, ControlFlowGraph, MemoryCategorizationContext};
use crate::mir::borrowck::MirBorrowCheckResult;
use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use crate::psi::ext::{RsNamedElement, RsTraitOrImpl};
use crate::resolve::ImplLookup;
use crate::resolve::known_items::*;
use crate::types::infer::{
    Adjustment, ExpectedType, RsInferenceContext, RsInferenceData, RsInferenceResult, TyLowering,
};
use crate::types::ty::ty::Ty;

const TYPE_INFERENCE_KEY: CacheNs = CacheNs::new("org.rust.lang.core.types.TYPE_INFERENCE_KEY");
const BORROW_CHECKER_KEY: CacheNs = CacheNs::new("org.rust.lang.core.types.BORROW_CHECKER_KEY");
const MIR_BORROW_CHECKER_KEY: CacheNs =
    CacheNs::new("org.rust.lang.core.types.MIR_BORROW_CHECKER_KEY");
const CONTROL_FLOW_KEY: CacheNs = CacheNs::new("org.rust.lang.core.types.CONTROL_FLOW_KEY");
const LIVENESS_KEY: CacheNs = CacheNs::new("org.rust.lang.core.types.LIVENESS_KEY");

pub trait ExtensionsRsTypeReferenceExt {
    /// The type of the type reference without normalization of normalizable associated type
    /// projections.
    ///
    /// Consider the code:
    ///
    /// ```text
    /// struct S;
    /// trait Trait { type Type; }
    /// impl Trait for S { type Type = i32; }
    /// type A = <S as Trait>::Type;
    ///                      //^ The type reference
    /// ```
    ///
    /// `raw_type` returns the projection `<S as Trait>::Type` for the type reference in this
    /// case. If you need `i32` instead, use [`ExtensionsRsTypeReferenceExt::norm_type`].
    fn raw_type(&self, db: &RoverDb) -> Ty;

    /// The type of the type reference with normalization of normalizable associated type
    /// projections.
    fn norm_type(&self, db: &RoverDb) -> Ty;

    fn norm_type_impl_lookup(&self, db: &RoverDb, impl_lookup: &ImplLookup<'_>) -> Ty;

    fn norm_type_rs_inference_context<'db>(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
    ) -> Ty;

    fn lifetime_elidable(&self, db: &RoverDb) -> bool;
}

impl ExtensionsRsTypeReferenceExt for PsiNode<RsTypeReference> {
    fn raw_type(&self, db: &RoverDb) -> Ty {
        TyLowering::lower_type_reference(db, self)
    }

    fn norm_type(&self, db: &RoverDb) -> Ty {
        todo!()
    }

    fn norm_type_impl_lookup(&self, db: &RoverDb, impl_lookup: &ImplLookup<'_>) -> Ty {
        todo!()
    }

    fn norm_type_rs_inference_context<'db>(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
    ) -> Ty {
        ctx.fully_normalize_associated_types_in(lookup, &self.raw_type(db))
    }

    fn lifetime_elidable(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

/// The inference result of `owner`, cached until the Rust structure or the tree of `owner`
/// changes.
pub fn self_inference_result(
    db: &RoverDb,
    owner: &AnyRsInferenceContextOwner,
) -> Arc<RsInferenceResult> {
    todo!()
}

pub trait ExtensionsRsInferenceContextOwnerExt {
    fn self_inference_result(&self, db: &RoverDb) -> Arc<RsInferenceResult>;

    fn borrow_check_result(&self, db: &RoverDb) -> Option<Arc<BorrowCheckResult>>;

    fn mir_borrow_check_result(&self, db: &RoverDb) -> Option<Arc<MirBorrowCheckResult>>;

    fn control_flow_graph(&self, db: &RoverDb) -> Option<Arc<ControlFlowGraph>>;

    fn liveness(&self, db: &RoverDb) -> Option<Arc<Liveness>>;
}

impl ExtensionsRsInferenceContextOwnerExt for AnyRsInferenceContextOwner {
    fn self_inference_result(&self, db: &RoverDb) -> Arc<RsInferenceResult> {
        self_inference_result(db, self)
    }

    fn borrow_check_result(&self, db: &RoverDb) -> Option<Arc<BorrowCheckResult>> {
        todo!()
    }

    fn mir_borrow_check_result(&self, db: &RoverDb) -> Option<Arc<MirBorrowCheckResult>> {
        todo!()
    }

    fn control_flow_graph(&self, db: &RoverDb) -> Option<Arc<ControlFlowGraph>> {
        todo!()
    }

    fn liveness(&self, db: &RoverDb) -> Option<Arc<Liveness>> {
        todo!()
    }
}

pub trait ExtensionsPsiElementExt {
    /// The innermost context that owns the type inference of the element.
    fn inference_context_owner(&self, db: &RoverDb) -> Option<AnyRsInferenceContextOwner>;

    fn inference(&self, db: &RoverDb) -> Option<Arc<RsInferenceResult>>;
}

impl<T: PsiElement + ?Sized> ExtensionsPsiElementExt for T {
    fn inference_context_owner(&self, db: &RoverDb) -> Option<AnyRsInferenceContextOwner> {
        let mut contexts = self.contexts(db).peekable();
        while let Some(it) = contexts.next() {
            let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(it) else {
                continue;
            };
            if !matches!(owner, AnyRsInferenceContextOwner::Path(_))
                || contexts.peek().is_some_and(is_allowed_path_parent)
            {
                return Some(owner);
            }
        }
        None
    }

    fn inference(&self, db: &RoverDb) -> Option<Arc<RsInferenceResult>> {
        self.inference_context_owner(db)
            .map(|owner| self_inference_result(db, &owner))
    }
}

fn is_allowed_path_parent(element: &PsiNode<RsNode>) -> bool {
    matches!(
        element.kind(),
        SyntaxKind::PATH_TYPE
            | SyntaxKind::TRAIT_REF
            | SyntaxKind::STRUCT_LITERAL
            | SyntaxKind::ASSOC_TYPE_BINDING
            | SyntaxKind::PATH
    )
}

pub trait ExtensionsRsPatBindingExt {
    fn type_(&self, db: &RoverDb) -> Ty;
}

impl ExtensionsRsPatBindingExt for PsiNode<RsPatBinding> {
    fn type_(&self, db: &RoverDb) -> Ty {
        self.inference(db)
            .map_or_else(Ty::unknown, |it| it.get_binding_type(db, self))
    }
}

pub trait ExtensionsRsPatExt {
    fn type_(&self, db: &RoverDb) -> Ty;
}

impl ExtensionsRsPatExt for PsiNode<RsPat> {
    fn type_(&self, db: &RoverDb) -> Ty {
        self.inference(db)
            .map_or_else(Ty::unknown, |it| it.get_pat_type(self))
    }
}

pub trait ExtensionsRsPatFieldExt {
    fn type_(&self, db: &RoverDb) -> Ty;
}

impl ExtensionsRsPatFieldExt for PsiNode<RsPatField> {
    fn type_(&self, db: &RoverDb) -> Ty {
        self.inference(db)
            .map_or_else(Ty::unknown, |it| it.get_pat_field_type(self))
    }
}

pub trait ExtensionsRsExprExt {
    fn type_(&self, db: &RoverDb) -> Ty;

    /// The type of the expression after the adjustments applied to it, e.g. auto-borrows.
    fn adjusted_type(&self, db: &RoverDb) -> Ty;

    fn adjustments(&self, db: &RoverDb) -> Vec<Adjustment>;

    fn expected_type(&self, db: &RoverDb) -> Option<Ty>;

    fn expected_type_coercable(&self, db: &RoverDb) -> Option<ExpectedType>;

    /// The element the expression refers to, e.g. the function of a call or the field of a
    /// field access.
    fn declaration(&self, db: &RoverDb) -> Option<AnyRsElement>;

    fn cmt(&self, db: &RoverDb) -> Option<Cmt>;

    fn is_mutable(&self, db: &RoverDb) -> bool;

    fn is_immutable(&self, db: &RoverDb) -> bool;
}

impl ExtensionsRsExprExt for PsiNode<RsExpr> {
    fn type_(&self, db: &RoverDb) -> Ty {
        self.inference(db)
            .map_or_else(Ty::unknown, |it| it.get_expr_type(self))
    }

    fn adjusted_type(&self, db: &RoverDb) -> Ty {
        self.adjustments(db)
            .pop()
            .map_or_else(|| self.type_(db), |it| it.target)
    }

    fn adjustments(&self, db: &RoverDb) -> Vec<Adjustment> {
        todo!()
    }

    fn expected_type(&self, db: &RoverDb) -> Option<Ty> {
        self.expected_type_coercable(db).map(|it| it.ty)
    }

    fn expected_type_coercable(&self, db: &RoverDb) -> Option<ExpectedType> {
        self.inference(db).map(|it| it.get_expected_expr_type(self))
    }

    fn declaration(&self, db: &RoverDb) -> Option<AnyRsElement> {
        todo!()
    }

    fn cmt(&self, db: &RoverDb) -> Option<Cmt> {
        let lookup = self.impl_lookup(db);
        let inference = self.inference(db)?;
        Some(MemoryCategorizationContext::new(&lookup, &*inference).process_expr(self))
    }

    fn is_mutable(&self, db: &RoverDb) -> bool {
        !self.type_(db).is_unknown() && self.cmt(db).is_some_and(|it| it.is_mutable())
    }

    fn is_immutable(&self, db: &RoverDb) -> bool {
        !self.type_(db).is_unknown() && self.cmt(db).is_some_and(|it| !it.is_mutable())
    }
}

pub trait ExtensionsRsStructLiteralFieldExt {
    fn type_(&self, db: &RoverDb) -> Ty;

    fn adjustments(&self, db: &RoverDb) -> Vec<Adjustment>;
}

impl ExtensionsRsStructLiteralFieldExt for PsiNode<RsStructLiteralField> {
    fn type_(&self, db: &RoverDb) -> Ty {
        todo!()
    }

    fn adjustments(&self, db: &RoverDb) -> Vec<Adjustment> {
        todo!()
    }
}

pub trait ExtensionsRsTraitOrImplExt {
    /// The type of `Self` inside the trait or impl.
    fn self_type(&self, db: &RoverDb) -> Ty;
}

impl<T: RsTraitOrImpl + ?Sized> ExtensionsRsTraitOrImplExt for T {
    fn self_type(&self, db: &RoverDb) -> Ty {
        todo!()
    }
}

pub trait ExtensionsRsElementExt {
    fn impl_lookup<'db>(&self, db: &'db RoverDb) -> ImplLookup<'db>;

    fn impl_lookup_and_known_items<'db>(&self, db: &'db RoverDb) -> (ImplLookup<'db>, KnownItems);
}

impl<T: RsElement> ExtensionsRsElementExt for T {
    fn impl_lookup<'db>(&self, db: &'db RoverDb) -> ImplLookup<'db> {
        ImplLookup::relative_to(db, self)
    }

    fn impl_lookup_and_known_items<'db>(&self, db: &'db RoverDb) -> (ImplLookup<'db>, KnownItems) {
        (self.impl_lookup(db), self.known_items(db))
    }
}

/// Conversions of possibly absent named elements, e.g. known items, to types.
pub trait ExtensionsRsNamedElementExt {
    /// The declared type of the element, unknown if it is absent or doesn't declare a type.
    fn as_ty(&self, db: &RoverDb) -> Ty;

    /// The declared type of the element with its type parameters bound to `subst`
    /// positionally.
    fn as_ty_with_subst(&self, db: &RoverDb, subst: &[Ty]) -> Ty;
}

impl<T: RsNamedElement> ExtensionsRsNamedElementExt for Option<T> {
    fn as_ty(&self, db: &RoverDb) -> Ty {
        todo!()
    }

    fn as_ty_with_subst(&self, db: &RoverDb, subst: &[Ty]) -> Ty {
        todo!()
    }
}
