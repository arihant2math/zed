//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/CheckMatchUtils.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsExpr, RsFieldDecl, RsMatchArm, RsMatchExpr, RsPat, RsPatField,
};

use crate::check_match::pattern::Pattern;
use crate::check_match::pattern_kind::PatternKind;
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::types::consts::const_::ConstExprValue;
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyKind};

/// The match patterns can't be analyzed (unresolved paths, unevaluable constants, unsupported
/// pattern kinds or ill-typed matrices).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CheckMatchException(pub String);

impl CheckMatchException {
    pub fn new(message: impl Into<String>) -> CheckMatchException {
        CheckMatchException(message.into())
    }
}

pub type Matrix = Vec<Vec<Pattern>>;

pub trait CheckMatchUtilsRsMatchExprExt {
    /// The patterns missing from the match arms, or `None` if the match is exhaustive or can't
    /// be analyzed.
    fn check_exhaustive(&self, db: &RoverDb) -> Option<Vec<Pattern>>;
}

impl CheckMatchUtilsRsMatchExprExt for PsiNode<RsMatchExpr> {
    fn check_exhaustive(&self, db: &RoverDb) -> Option<Vec<Pattern>> {
        todo!()
    }
}

fn do_check_exhaustive(
    db: &RoverDb,
    match_: &PsiNode<RsMatchExpr>,
) -> Result<Option<Vec<Pattern>>, CheckMatchException> {
    todo!()
}

pub trait CheckMatchUtilsMatrixExt {
    /// Checks if all the patterns have the same type.
    fn is_well_typed(&self) -> bool;

    /// The type of the first column of the matrix, or `None` for an empty matrix. Fails if the
    /// patterns in the first column have different types.
    fn first_column_type(&self) -> Result<Option<Ty>, CheckMatchException>;

    fn first_column(&self) -> Vec<&Pattern>;
}

impl CheckMatchUtilsMatrixExt for [Vec<Pattern>] {
    fn is_well_typed(&self) -> bool {
        let patterns = || self.iter().flatten();
        let variant_patterns_types_are_valid = patterns().all(|pattern| match &pattern.kind {
            PatternKind::Variant { item, .. } => matches!(
                pattern.ty.kind(),
                TyKind::Adt(adt) if matches!(&adt.item, AnyRsStructOrEnumItemElement::EnumItem(it) if it == item)
            ),
            _ => true,
        });
        if !variant_patterns_types_are_valid {
            return false;
        }

        let mut types = patterns().map(|pattern| &pattern.ty);
        match types.next() {
            Some(first) => types.all(|ty| ty == first),
            None => true,
        }
    }

    fn first_column_type(&self) -> Result<Option<Ty>, CheckMatchException> {
        let mut types = self.first_column().into_iter().map(|pattern| &pattern.ty);
        let Some(first) = types.next() else {
            return Ok(None);
        };
        if types.all(|ty| ty == first) {
            Ok(Some(first.clone()))
        } else {
            Err(CheckMatchException::new(
                "Ambiguous type of the first column",
            ))
        }
    }

    fn first_column(&self) -> Vec<&Pattern> {
        self.iter().filter_map(|row| row.first()).collect()
    }
}

pub trait CheckMatchUtilsRsMatchArmsExt {
    /// Calculates the pattern matrix by splitting or-patterns across different rows.
    fn calculate_matrix(&self, db: &RoverDb) -> Result<Matrix, CheckMatchException>;
}

impl CheckMatchUtilsRsMatchArmsExt for [PsiNode<RsMatchArm>] {
    fn calculate_matrix(&self, db: &RoverDb) -> Result<Matrix, CheckMatchException> {
        todo!()
    }
}

fn expr_value(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<ConstExprValue> {
    todo!()
}

/// `lower_pattern_unadjusted` in rustc.
fn pat_kind(db: &RoverDb, pat: &PsiNode<RsPat>) -> Result<PatternKind, CheckMatchException> {
    todo!()
}

fn create_pattern_for_field<F: RsFieldDecl>(
    db: &RoverDb,
    pat_field: Option<&PsiNode<RsPatField>>,
    field: &PsiNode<F>,
) -> Result<Pattern, CheckMatchException> {
    todo!()
}

/// `lower_variant_or_leaf` in rustc.
fn get_leaf_or_variant(
    db: &RoverDb,
    item: &AnyRsElement,
    sub_patterns: Vec<Pattern>,
) -> Result<PatternKind, CheckMatchException> {
    todo!()
}

fn lower(db: &RoverDb, pat: &PsiNode<RsPat>) -> Result<Pattern, CheckMatchException> {
    todo!()
}
