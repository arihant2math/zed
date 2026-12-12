//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/CheckMatchUtils.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsExpr, RsMatchArm, RsMatchExpr, RsPat, RsPatConst, RsPatField,
};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::check_match::constructor::Constructor;
use crate::check_match::pattern::Pattern;
use crate::check_match::pattern_kind::PatternKind;
use crate::check_match::usefulness::{Usefulness, is_useful};
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    AnyRsFieldsOwner, RsBlockExt, RsDocAndAttributeOwnerExt, RsElementExt, RsEnumVariantExt,
    RsFieldDecl, RsFieldsOwnerExt, RsMatchArmExt, RsMatchExprExt, RsNamedElement, RsPatFieldExt,
    RsPatRangeExt, RsReferenceElement,
};
use crate::types::consts::const_::{ConstExprValue, ConstKind};
use crate::types::extensions::{
    ExtensionsRsExprExt, ExtensionsRsPatBindingExt, ExtensionsRsPatExt,
    ExtensionsRsTypeReferenceExt,
};
use crate::types::infer::fold::FoldExt;
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyKind};
use crate::utils::evaluation::{ConstExprEvaluatorRsExprExt, PathExprResolver};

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
        let expr_type = self.expr(db)?.type_(db);
        if expr_type.contains_ty_of_class(Ty::is_unknown) {
            return None;
        }
        do_check_exhaustive(db, self).ok().flatten()
    }
}

fn do_check_exhaustive(
    db: &RoverDb,
    match_: &PsiNode<RsMatchExpr>,
) -> Result<Option<Vec<Pattern>>, CheckMatchException> {
    let Some(expr) = match_.expr(db) else {
        return Ok(None);
    };
    let matched_expr_type = expr.type_(db);
    if matched_expr_type.contains_ty_of_class(Ty::is_unknown) {
        return Ok(None);
    }
    // match on uninhabited type is exhaustive
    if !Constructor::is_inhabited(db, &matched_expr_type)? {
        return Ok(None);
    }

    let arms: Vec<_> = match_
        .arms(db)
        .into_iter()
        .filter(|arm| {
            arm.syntax_node(db).match_arm_guard().is_none() && arm.exists_after_expansion_self(db)
        })
        .collect();
    let matrix = arms.calculate_matrix(db)?;
    if !matrix.is_well_typed() {
        return Ok(None);
    }

    let wild = Pattern::wild(matched_expr_type);
    let useful = is_useful(
        db,
        &matrix,
        &[wild],
        true,
        match_.crate_root(db).as_ref(),
        true,
    )?;

    // If `_` pattern is useful, the match is not exhaustive
    if let Usefulness::UsefulWithWitness { witnesses } = useful {
        return Ok(Some(
            witnesses
                .into_iter()
                .filter_map(|witness| {
                    let mut patterns = witness.patterns;
                    (patterns.len() == 1).then(|| patterns.remove(0))
                })
                .collect(),
        ));
    }
    Ok(None)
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
        let mut matrix = Matrix::new();
        for arm in self {
            #[allow(deprecated)]
            let pat_list = arm.pat_list(db);
            for pat in pat_list {
                matrix.push(vec![lower(db, &pat)?]);
            }
        }
        Ok(matrix)
    }
}

fn expr_value(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<ConstExprValue> {
    let resolver = PathExprResolver::default();
    match expr.evaluate(db, &expr.type_(db), Some(&resolver)).kind() {
        ConstKind::Value(value) => Some(value.expr.clone()),
        _ => None,
    }
}

/// The expression of a constant pattern. An inline `const { ... }` pattern stands for the
/// value of its block, so it is replaced by the tail expression of the block.
fn pat_const_expr(db: &RoverDb, pat_const: &RsPatConst) -> Option<PsiNode<RsExpr>> {
    match pat_const.expr()? {
        RsExpr::BlockExpr(block_expr) if block_expr.const_().is_some() => {
            PsiNode::new(block_expr).block(db)?.expanded_tail_expr(db)
        }
        expr => Some(PsiNode::new(expr)),
    }
}

/// `lower_pattern_unadjusted` in rustc.
fn pat_kind(db: &RoverDb, pat: &PsiNode<RsPat>) -> Result<PatternKind, CheckMatchException> {
    match pat.syntax_node(db) {
        RsPat::PatIdent(pat_ident) => {
            if pat_ident.pat().is_some() {
                return Err(CheckMatchException::new("Support `x @ pat`"));
            }
            let binding = pat_ident
                .pat_binding()
                .map(PsiNode::new)
                .ok_or_else(|| CheckMatchException::new("Invalid RsPatIdent"))?;
            let resolved = binding
                .reference(db)
                .and_then(|reference| reference.resolve(db));
            match resolved {
                Some(AnyRsElement::EnumVariant(variant)) => Ok(PatternKind::Variant {
                    item: variant.parent_enum(db),
                    variant,
                    sub_patterns: Vec::new(),
                }),
                Some(AnyRsElement::Constant(constant)) => {
                    let value = constant
                        .expr(db)
                        .and_then(|expr| expr_value(db, &expr))
                        .ok_or_else(|| {
                            CheckMatchException::new(format!(
                                "Can't evaluate constant {}",
                                constant.text(db)
                            ))
                        })?;
                    Ok(PatternKind::Const { value })
                }
                _ => Ok(PatternKind::Binding {
                    ty: binding.type_(db),
                    name: binding.name(db).unwrap_or_default(),
                }),
            }
        }

        RsPat::PatWild(_) => Ok(PatternKind::Wild),

        RsPat::PatTup(pat_tup) => {
            let sub_patterns = pat_tup
                .pat_list()
                .map(|pat| lower(db, &PsiNode::new(pat)))
                .collect::<Result<_, _>>()?;
            Ok(PatternKind::Leaf { sub_patterns })
        }

        RsPat::PatStruct(pat_struct) => {
            let path = pat_struct
                .path()
                .map(PsiNode::new)
                .ok_or_else(|| CheckMatchException::new("Can't resolve pattern path"))?;
            let resolved = path
                .reference(db)
                .and_then(|reference| reference.resolve(db))
                .ok_or_else(|| {
                    CheckMatchException::new(format!("Can't resolve {}", path.text(db)))
                })?;
            let item = AnyRsFieldsOwner::from_psi_node(resolved.psi()).ok_or_else(|| {
                CheckMatchException::new(format!("Can't resolve {}", path.text(db)))
            })?;

            let pat_fields: Vec<PsiNode<RsPatField>> =
                pat_struct.pat_field_list().map(PsiNode::new).collect();
            let name_to_pat_field: FxHashMap<SmolStr, &PsiNode<RsPatField>> = pat_fields
                .iter()
                .map(|pat_field| (pat_field.pat_field_kind(db).field_name(db), pat_field))
                .collect();

            let mut sub_patterns = Vec::new();
            for field in item.named_fields(db) {
                let pat_field = field
                    .name(db)
                    .and_then(|name| name_to_pat_field.get(&name).copied());
                sub_patterns.push(create_pattern_for_field(db, pat_field, &field)?);
            }
            for (index, field) in item.positional_fields(db).iter().enumerate() {
                sub_patterns.push(create_pattern_for_field(db, pat_fields.get(index), field)?);
            }

            get_leaf_or_variant(db, &resolved, sub_patterns)
        }

        RsPat::PatTupleStruct(pat_tuple_struct) => {
            let path = pat_tuple_struct
                .path()
                .map(PsiNode::new)
                .ok_or_else(|| CheckMatchException::new("Can't resolve pattern path"))?;
            let item = path
                .reference(db)
                .and_then(|reference| reference.resolve(db))
                .ok_or_else(|| {
                    CheckMatchException::new(format!("Can't resolve {}", path.text(db)))
                })?;
            let sub_patterns = pat_tuple_struct
                .pat_list()
                .map(|pat| lower(db, &PsiNode::new(pat)))
                .collect::<Result<_, _>>()?;

            get_leaf_or_variant(db, &item, sub_patterns)
        }

        RsPat::PatConst(pat_const) => {
            let expr = pat_const_expr(db, &pat_const)
                .ok_or_else(|| CheckMatchException::new("Incomplete constant"))?;
            let ty = expr.type_(db);
            if let TyKind::Adt(adt) = ty.kind() {
                let AnyRsStructOrEnumItemElement::EnumItem(item) = &adt.item else {
                    return Err(CheckMatchException::new("Unresolved constant"));
                };
                let path = match expr.syntax_node(db) {
                    RsExpr::PathExpr(path_expr) => PsiNode::new(path_expr).path(db),
                    _ => {
                        return Err(CheckMatchException::new(format!(
                            "Can't resolve {}",
                            expr.text(db)
                        )));
                    }
                };
                let path = path.ok_or_else(|| {
                    CheckMatchException::new(format!("Can't resolve {}", expr.text(db)))
                })?;
                let variant = path
                    .reference(db)
                    .and_then(|reference| reference.resolve(db))
                    .and_then(|resolved| match resolved {
                        AnyRsElement::EnumVariant(variant) => Some(variant),
                        _ => None,
                    })
                    .ok_or_else(|| {
                        CheckMatchException::new(format!("Can't resolve {}", path.text(db)))
                    })?;
                Ok(PatternKind::Variant {
                    item: item.clone(),
                    variant,
                    sub_patterns: Vec::new(),
                })
            } else {
                let value = expr_value(db, &expr).ok_or_else(|| {
                    CheckMatchException::new(format!("Can't evaluate constant {}", expr.text(db)))
                })?;
                Ok(PatternKind::Const { value })
            }
        }

        RsPat::PatRange(pat_range) => {
            let incomplete = || CheckMatchException::new("Incomplete range");
            let pat_range = PsiNode::new(pat_range);
            let bound = |pat_const: Option<PsiNode<RsPatConst>>| {
                pat_const
                    .map(|pat_const| {
                        pat_const_expr(db, &pat_const.syntax_node(db))
                            .and_then(|expr| expr_value(db, &expr))
                            .ok_or_else(incomplete)
                    })
                    .transpose()
            };
            let is_inclusive = pat_range.is_inclusive(db);
            let (lc, rc, is_inclusive) =
                match (bound(pat_range.start(db))?, bound(pat_range.end(db))?) {
                    (Some(lc), Some(rc)) => (lc, rc, is_inclusive),
                    (lc, rc) => {
                        let (min, max) =
                            Constructor::int_bounds(&pat.type_(db)).ok_or_else(incomplete)?;
                        match (lc, rc) {
                            (Some(lc), None) => (lc, max, true),
                            (None, Some(rc)) => (min, rc, is_inclusive),
                            _ => return Err(incomplete()),
                        }
                    }
                };
            Ok(PatternKind::Range {
                lc,
                rc,
                is_inclusive,
            })
        }

        RsPat::PatRef(pat_ref) => {
            let sub_pattern = pat_ref
                .pat()
                .ok_or_else(|| CheckMatchException::new("Incomplete reference pattern"))?;
            Ok(PatternKind::Deref {
                sub_pattern: Box::new(lower(db, &PsiNode::new(sub_pattern))?),
            })
        }

        RsPat::PatMacro(_) => Err(CheckMatchException::new("Macro patterns are not supported")),
        RsPat::PatSlice(_) => Err(CheckMatchException::new("Slice patterns are not supported")),
        pat => Err(CheckMatchException::new(format!(
            "Unsupported pattern {}",
            PsiNode::new(pat).text(db)
        ))),
    }
}

fn create_pattern_for_field(
    db: &RoverDb,
    pat_field: Option<&PsiNode<RsPatField>>,
    field: &impl RsFieldDecl,
) -> Result<Pattern, CheckMatchException> {
    let Some(pat_field) = pat_field else {
        let field_type = field
            .type_reference(db)
            .map(|type_reference| type_reference.norm_type(db))
            .ok_or_else(|| CheckMatchException::new("Field type = null"))?;
        return Ok(Pattern::new(field_type, PatternKind::Wild));
    };

    let pat_field = pat_field.syntax_node(db);
    if let Some(pat) = pat_field.pat_field_full().and_then(|full| full.pat()) {
        return lower(db, &PsiNode::new(pat));
    }
    let binding = pat_field
        .pat_binding()
        .map(PsiNode::new)
        .ok_or_else(|| CheckMatchException::new("Invalid RsPatField"))?;
    let ty = binding.type_(db);
    Ok(Pattern::new(
        ty.clone(),
        PatternKind::Binding {
            ty,
            name: binding.name(db).unwrap_or_default(),
        },
    ))
}

/// `lower_variant_or_leaf` in rustc.
fn get_leaf_or_variant(
    db: &RoverDb,
    item: &AnyRsElement,
    sub_patterns: Vec<Pattern>,
) -> Result<PatternKind, CheckMatchException> {
    match item {
        AnyRsElement::EnumVariant(variant) => Ok(PatternKind::Variant {
            item: variant.parent_enum(db),
            variant: variant.clone(),
            sub_patterns,
        }),
        AnyRsElement::StructItem(_) => Ok(PatternKind::Leaf { sub_patterns }),
        _ => Err(CheckMatchException::new(format!(
            "Impossible case {item:?}"
        ))),
    }
}

fn lower(db: &RoverDb, pat: &PsiNode<RsPat>) -> Result<Pattern, CheckMatchException> {
    Ok(Pattern::new(pat.type_(db), pat_kind(db, pat)?))
}
