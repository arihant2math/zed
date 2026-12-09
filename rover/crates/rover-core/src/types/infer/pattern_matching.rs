//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/PatternMatching.kt

use rover_base::openapiext::testmark::Testmark;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding};

use crate::psi::element::PsiNode;
use crate::psi::ext::RsBindingModeKind;
use crate::types::consts::const_::Const;
use crate::types::infer::type_inference_walker::RsTypeInferenceWalker;
use crate::types::ty::{Ty, TyArray};

pub trait PatternMatchingExt {
    /// Infers the types of the bindings of the pattern matched against a value of type `type_`
    /// and writes them to the inference context. `def_bm` is the default binding mode, which is
    /// `BindByValue(Mutability::Immutable)` at the top level.
    fn extract_bindings(
        &self,
        fcx: &mut RsTypeInferenceWalker<'_, '_>,
        type_: Ty,
        def_bm: RsBindingModeKind,
    );
}

impl PatternMatchingExt for PsiNode<RsPat> {
    fn extract_bindings(
        &self,
        fcx: &mut RsTypeInferenceWalker<'_, '_>,
        type_: Ty,
        def_bm: RsBindingModeKind,
    ) {
        todo!()
    }
}

fn is_rest(db: &RoverDb, pat: &PsiNode<RsPat>) -> bool {
    todo!()
}

fn infer_slice_pats_types(
    fcx: &mut RsTypeInferenceWalker<'_, '_>,
    pat_list: &[PsiNode<RsPat>],
    bm: RsBindingModeKind,
    slice_type: &Ty,
) {
    todo!()
}

/// The size of the array matched by the rest pattern of `pat_list`.
fn calc_rest_size(db: &RoverDb, pat_list: &[PsiNode<RsPat>], array_ty: &TyArray) -> Const {
    todo!()
}

fn infer_tuple_fields_types(
    fcx: &mut RsTypeInferenceWalker<'_, '_>,
    pat_list: &[PsiNode<RsPat>],
    bm: RsBindingModeKind,
    tuple_size: usize,
    type_: impl Fn(usize) -> Ty,
) {
    todo!()
}

fn binding_infer_type(
    db: &RoverDb,
    binding: &PsiNode<RsPatBinding>,
    expected: Ty,
    def_bm: RsBindingModeKind,
) -> Ty {
    todo!()
}

fn strip_references(ty: &Ty, def_bm: RsBindingModeKind) -> (Ty, RsBindingModeKind) {
    todo!()
}

#[derive(Debug, Clone, Copy)]
pub struct PatternMatchingTestMarks;

impl PatternMatchingTestMarks {
    pub const MULTIPLE_REST_PATS: Testmark =
        Testmark::new("PatternMatchingTestMarks.MultipleRestPats");
    pub const NEGATIVE_REST_SIZE: Testmark =
        Testmark::new("PatternMatchingTestMarks.NegativeRestSize");
}
