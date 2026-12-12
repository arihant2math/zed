//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/MirTest.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsEnumItem;

use crate::mir::MirBuilder;
use crate::mir::building::PlaceBuilder;
use crate::mir::schemas::impls::{MirBasicBlockImpl, MirSwitchTargetsImpl};
use crate::mir::schemas::{
    MirCandidate, MirMatchPair, MirOperand, MirProjectionElem, MirRvalue, MirSpan,
};
use crate::psi::element::PsiNode;
use crate::psi::ext::RsEnumItemExt;
use crate::thir::{MirDiscriminant, MirVariantIndex, ThirFieldPat, ThirPatKind};
use crate::types::ty::{Ty, TyInteger, TyKind};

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
        match &self.kind {
            MirTestKind::Eq | MirTestKind::Range | MirTestKind::Len => 2,
            MirTestKind::Switch { item, .. } => item.variants(db).len() + 1,
            MirTestKind::SwitchInt => panic!("not implemented: SwitchInt test targets"),
        }
    }

    pub fn test(db: &RoverDb, match_pair: &MirMatchPair) -> MirTest {
        let pattern = &match_pair.pattern;
        let span = pattern.source.clone();
        match &pattern.kind {
            ThirPatKind::Variant { item, .. } => MirTest::new(
                span,
                MirTestKind::Switch {
                    item: item.clone(),
                    variants: vec![false; item.variants(db).len()],
                },
            ),
            ThirPatKind::Const => panic!("not implemented: const pattern test"),
            ThirPatKind::Range => panic!("not implemented: range pattern test"),
            ThirPatKind::Slice => panic!("not implemented: slice pattern test"),
            ThirPatKind::Or => panic!("Or-patterns should have already been handled"),
            ThirPatKind::AscribeUserType
            | ThirPatKind::Array
            | ThirPatKind::Wild
            | ThirPatKind::Binding { .. }
            | ThirPatKind::Leaf { .. }
            | ThirPatKind::Deref { .. } => panic!("Simplifiable pattern found"),
        }
    }
}

pub fn add_variants_to_switch(
    test_place: &PlaceBuilder,
    candidate: &MirCandidate,
    variants: &mut [bool],
) -> bool {
    let Some(match_pair) = candidate
        .match_pairs
        .iter()
        .find(|it| it.place == *test_place)
    else {
        return false;
    };
    match &match_pair.pattern.kind {
        ThirPatKind::Variant { variant_index, .. } => {
            variants[*variant_index] = true;
            true
        }
        _ => false,
    }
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
        let place = place_builder.to_place();
        match &test.kind {
            MirTestKind::Switch { variants, .. } => {
                let target_blocks = make_target_blocks(self);
                let num_enum_variants = variants.len();
                debug_assert_eq!(target_blocks.len(), num_enum_variants + 1);
                let Some(otherwise_block) = target_blocks.last().cloned() else {
                    return;
                };
                let values_and_targets = variants
                    .iter()
                    .enumerate()
                    .filter(|&(_, &is_set)| is_set)
                    .map(|(index, _)| (index as MirDiscriminant, target_blocks[index].clone()))
                    .collect();
                let switch_targets = MirSwitchTargetsImpl::new(values_and_targets, otherwise_block);
                let discr_ty = Ty::integer(TyInteger::ISize);
                let discr = self.temp(&discr_ty, &test.span);
                block.push_assign(
                    discr.clone(),
                    MirRvalue::Discriminant(place),
                    self.source_info(&scrutinee_span),
                );
                block.terminate_with_switch_int(
                    MirOperand::Move(discr),
                    Arc::new(switch_targets),
                    Some(self.source_info(&match_start_span)),
                );
            }
            MirTestKind::SwitchInt => panic!("not implemented: SwitchInt test"),
            MirTestKind::Eq => panic!("not implemented: Eq test"),
            MirTestKind::Range => panic!("not implemented: Range test"),
            MirTestKind::Len => panic!("not implemented: Len test"),
        }
    }
}

pub fn sort_candidate(
    db: &RoverDb,
    test_place: &PlaceBuilder,
    test: &MirTest,
    candidate: &mut MirCandidate,
) -> Option<usize> {
    let match_pair_index = candidate
        .match_pairs
        .iter()
        .position(|it| it.place == *test_place)?;
    let pattern = candidate.match_pairs[match_pair_index].pattern.clone();
    match (&test.kind, &pattern.kind) {
        (
            MirTestKind::Switch {
                item: test_item, ..
            },
            ThirPatKind::Variant {
                item,
                variant_index,
                subpatterns,
            },
        ) => {
            debug_assert!(item == test_item);
            candidate_after_variant_switch(
                db,
                match_pair_index,
                item,
                *variant_index,
                subpatterns,
                candidate,
            );
            Some(*variant_index)
        }
        (MirTestKind::Switch { .. }, _) => None,

        (MirTestKind::SwitchInt, ThirPatKind::Const) if is_switch_type(&pattern.ty) => {
            panic!("not implemented: SwitchInt test for const pattern")
        }
        (MirTestKind::SwitchInt, ThirPatKind::Range) => {
            panic!("not implemented: SwitchInt test for range pattern")
        }
        (MirTestKind::SwitchInt, _) => None,

        (MirTestKind::Len, ThirPatKind::Slice) => {
            panic!("not implemented: Len test for slice pattern")
        }

        (MirTestKind::Range, ThirPatKind::Range | ThirPatKind::Const) => {
            panic!("not implemented: Range test for range or const pattern")
        }
        (MirTestKind::Range, _) => None,

        (MirTestKind::Eq | MirTestKind::Len, _) => {
            panic!("not implemented: Eq or Len test candidate sorting")
        }
    }
}

fn candidate_after_variant_switch(
    db: &RoverDb,
    match_pair_index: usize,
    item: &PsiNode<RsEnumItem>,
    variant_index: MirVariantIndex,
    subpatterns: &[ThirFieldPat],
    candidate: &mut MirCandidate,
) {
    let match_pair = candidate.match_pairs.remove(match_pair_index);

    let downcast_place = match_pair.place.downcast(db, item, variant_index);
    let consequent_match_pairs = subpatterns.iter().map(|subpattern| {
        // e.g., `(x as Variant).0`
        let place = downcast_place.clone_project(MirProjectionElem::Field {
            field_index: subpattern.field,
            elem: subpattern.pattern.ty.clone(),
        });
        // e.g., `(x as Variant).0 @ P1`
        MirMatchPair::new(place, subpattern.pattern.clone())
    });
    candidate.match_pairs.extend(consequent_match_pairs);
}

fn is_switch_type(ty: &Ty) -> bool {
    ty.is_integral() || matches!(ty.kind(), TyKind::Char(_) | TyKind::Bool(_))
}
