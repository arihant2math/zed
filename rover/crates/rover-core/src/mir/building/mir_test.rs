//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/MirTest.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsEnumItem;

use crate::mir::MirBuilder;
use crate::mir::building::PlaceBuilder;
use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{MirCandidate, MirMatchPair, MirSpan};
use crate::psi::element::PsiNode;
use crate::thir::{MirVariantIndex, ThirFieldPat};
use crate::types::ty::{Ty, TyKind};

#[derive(Debug, Clone)]
pub struct MirTest {
    pub span: MirSpan,
    pub kind: MirTestKind,
}

#[derive(Debug, Clone)]
pub enum MirTestKind {
    /// Test what enum variant a value is.
    Switch {
        /// The enum type being tested.
        item: PsiNode<RsEnumItem>,
        /// The set of variants that we should create a branch for. We also create an additional
        /// "otherwise" case.
        variants: Vec<bool>,
    },
    SwitchInt,
    Eq,
    Range,
    Len,
}

impl MirTest {
    pub fn new(span: MirSpan, kind: MirTestKind) -> MirTest {
        MirTest { span, kind }
    }

    pub fn targets(&self, db: &RoverDb) -> usize {
        todo!()
    }

    pub fn test(db: &RoverDb, match_pair: &MirMatchPair) -> MirTest {
        todo!()
    }
}

pub fn add_variants_to_switch(
    test_place: &PlaceBuilder,
    candidate: &MirCandidate,
    variants: &mut [bool],
) -> bool {
    todo!()
}

pub trait MirTestExt {
    fn perform_test(
        &mut self,
        match_start_span: MirSpan,
        scrutinee_span: MirSpan,
        block: &MirBasicBlockImpl,
        place_builder: &PlaceBuilder,
        test: &MirTest,
        make_target_blocks: impl FnOnce(&mut Self) -> Vec<MirBasicBlockImpl>,
    );
}

impl MirTestExt for MirBuilder<'_> {
    fn perform_test(
        &mut self,
        match_start_span: MirSpan,
        scrutinee_span: MirSpan,
        block: &MirBasicBlockImpl,
        place_builder: &PlaceBuilder,
        test: &MirTest,
        make_target_blocks: impl FnOnce(&mut Self) -> Vec<MirBasicBlockImpl>,
    ) {
        todo!()
    }
}

pub fn sort_candidate(
    db: &RoverDb,
    test_place: &PlaceBuilder,
    test: &MirTest,
    candidate: &mut MirCandidate,
) -> Option<usize> {
    todo!()
}

fn candidate_after_variant_switch(
    db: &RoverDb,
    match_pair_index: usize,
    item: &PsiNode<RsEnumItem>,
    variant_index: MirVariantIndex,
    subpatterns: &[ThirFieldPat],
    candidate: &mut MirCandidate,
) {
    todo!()
}

fn is_switch_type(ty: &Ty) -> bool {
    ty.is_integral() || matches!(ty.kind(), TyKind::Char(_) | TyKind::Bool(_))
}
