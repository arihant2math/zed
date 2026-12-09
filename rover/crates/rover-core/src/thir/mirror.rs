//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/Mirror.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlock, RsEnumItem, RsEnumVariant, RsExpr, RsFieldDecl, RsFieldsOwner, RsMatchArm,
    RsMethodCall, RsNamedFieldDecl, RsPathExpr, RsStmt, RsStructLiteralField,
};

use crate::mir::schemas::{MirArm, MirSpan};
use crate::psi::element::{AnyRsElement, AnyRsInferenceContextOwner, PsiNode};
use crate::psi::ext::AnyRsFieldsOwner;
use crate::psi::ext::*;
use crate::thir::{FieldExpr, MirVariantIndex, ThirBlock, ThirError, ThirExpr, ThirStatement};
use crate::types::RvalueScopes;
use crate::types::infer::{Adjustment, RsInferenceResult};
use crate::types::regions::{Scope, ScopeTree};
use crate::types::ty::{AnyRsStructOrEnumItemElement, Ty};

pub type MirDiscriminant = i64;

pub struct MirrorContext<'db> {
    pub db: &'db RoverDb,
    pub region_scope_tree: ScopeTree,
    inference_result: Arc<RsInferenceResult>,
    rvalue_scopes: RvalueScopes,
    adjustment_span: Option<(PsiNode<RsExpr>, MirSpan)>,
}

impl<'db> MirrorContext<'db> {
    pub fn new(db: &'db RoverDb, context_owner: &AnyRsInferenceContextOwner) -> MirrorContext<'db> {
        todo!()
    }

    pub fn mirror_block(
        &mut self,
        block: &PsiNode<RsBlock>,
        ty: Ty,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    pub fn mirror_expr(
        &mut self,
        expr: &PsiNode<RsExpr>,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    /// Special case because of field shorthands.
    fn mirror_rs_struct_literal_field(
        &mut self,
        field: &PsiNode<RsStructLiteralField>,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L36
    fn complete_mirroring(
        &mut self,
        element: &AnyRsElement,
        mirrored: ThirExpr,
        adjustments: &[Adjustment],
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L265
    fn mirror_unadjusted(
        &mut self,
        expr: &PsiNode<RsExpr>,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    /// Lowers a condition (i.e. `cond` in `if cond` or `while cond`), wrapping it in a terminating
    /// scope so that temporaries created in the condition don't live beyond it.
    fn convert_cond(&mut self, cond: &PsiNode<RsExpr>) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    fn method_callee(
        &self,
        call: &PsiNode<RsMethodCall>,
        span: MirSpan,
        temp_lifetime: Option<Scope>,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    fn mirror_expr_cast(
        &mut self,
        source_expr: &PsiNode<RsExpr>,
        temp_lifetime: Option<Scope>,
        span: MirSpan,
        expr_ty: Ty,
        expr_span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    fn convert_arm(&mut self, arm: &PsiNode<RsMatchArm>) -> Result<MirArm, ThirError> {
        todo!()
    }

    fn field_refs(
        &mut self,
        field_literals: &[PsiNode<RsStructLiteralField>],
        field_declarations: &[PsiNode<RsNamedFieldDecl>],
    ) -> Result<Vec<FieldExpr>, ThirError> {
        todo!()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L881
    fn convert_rs_path_expr(
        &mut self,
        path: &PsiNode<RsPathExpr>,
        ty: Ty,
        source: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    fn convert_rs_struct_literal_field(
        &mut self,
        field: &PsiNode<RsStructLiteralField>,
        ty: Ty,
        source: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    fn convert_rs_element(
        &mut self,
        resolved: &AnyRsElement,
        ty: Ty,
        source: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    fn mirror_rs_block(
        &mut self,
        block: &PsiNode<RsBlock>,
        ty: Ty,
        source: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/block.rs#L12
    fn mirror_block_body(
        &mut self,
        block: &PsiNode<RsBlock>,
        source: MirSpan,
    ) -> Result<ThirBlock, ThirError> {
        todo!()
    }

    fn mirror_rs_stmts(
        &mut self,
        statements: &[PsiNode<RsStmt>],
        block: &PsiNode<RsBlock>,
    ) -> Result<Vec<ThirStatement>, ThirError> {
        todo!()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L99
    fn apply_adjustment(
        &self,
        psi_expr: &AnyRsElement,
        thir_expr: ThirExpr,
        adjustment: &Adjustment,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        todo!()
    }
}

fn has_let_expr(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

fn get_definition_and_variant_index(
    db: &RoverDb,
    owner: &AnyRsFieldsOwner,
) -> Result<(AnyRsStructOrEnumItemElement, MirVariantIndex), ThirError> {
    todo!()
}

pub trait MirrorRsEnumItemExt {
    fn index_of_variant(
        &self,
        db: &RoverDb,
        variant: &PsiNode<RsEnumVariant>,
    ) -> Option<MirVariantIndex>;

    fn discriminants(&self, db: &RoverDb) -> Vec<(MirVariantIndex, MirDiscriminant)>;
}

impl MirrorRsEnumItemExt for PsiNode<RsEnumItem> {
    fn index_of_variant(
        &self,
        db: &RoverDb,
        variant: &PsiNode<RsEnumVariant>,
    ) -> Option<MirVariantIndex> {
        self.variants(db).iter().position(|it| it == variant)
    }

    fn discriminants(&self, db: &RoverDb) -> Vec<(MirVariantIndex, MirDiscriminant)> {
        (0..self.variants(db).len())
            .map(|index| (index, index as MirDiscriminant))
            .collect()
    }
}

pub trait MirrorRsStructOrEnumItemElementExt {
    fn variant(&self, db: &RoverDb, index: MirVariantIndex) -> AnyRsFieldsOwner;
}

impl MirrorRsStructOrEnumItemElementExt for AnyRsStructOrEnumItemElement {
    fn variant(&self, db: &RoverDb, index: MirVariantIndex) -> AnyRsFieldsOwner {
        todo!()
    }
}

pub trait MirrorRsFieldsOwnerExt {
    fn index_of_field<F: RsFieldDecl>(&self, db: &RoverDb, field: &PsiNode<F>) -> Option<usize>;
}

impl<N: RsFieldsOwner> MirrorRsFieldsOwnerExt for PsiNode<N> {
    fn index_of_field<F: RsFieldDecl>(&self, db: &RoverDb, field: &PsiNode<F>) -> Option<usize> {
        todo!()
    }
}

impl MirrorRsFieldsOwnerExt for AnyRsFieldsOwner {
    fn index_of_field<F: RsFieldDecl>(&self, db: &RoverDb, field: &PsiNode<F>) -> Option<usize> {
        todo!()
    }
}
