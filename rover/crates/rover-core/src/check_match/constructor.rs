//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/Constructor.kt

use std::cmp::Ordering;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsEnumVariant;

use crate::check_match::check_match_utils::CheckMatchException;
use crate::psi::element::PsiNode;
use crate::psi::ext::{RsEnumItemExt, RsFieldsOwnerExt};
use crate::types::consts::const_::ConstExprValue;
use crate::types::infer::fold::FoldExt;
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyKind};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Constructor {
    /// The constructor of all patterns that don't vary by constructor, e.g. struct patterns and
    /// fixed-length arrays
    Single,

    /// Enum variants
    Variant { variant: PsiNode<RsEnumVariant> },

    /// Literal values
    ConstantValue { value: ConstExprValue },

    /// Ranges of literal values (`2..=5` and `2..5`)
    ConstantRange {
        start: ConstExprValue,
        end: ConstExprValue,
        include_end: bool,
    },

    /// Array patterns of length n
    Slice { size: usize },
}

impl Constructor {
    pub fn arity(&self, db: &RoverDb, type_: &Ty) -> Result<usize, CheckMatchException> {
        match type_.kind() {
            TyKind::Tuple(tuple) => Ok(tuple.types.len()),
            TyKind::Slice(_) | TyKind::Array(_) => match self {
                Constructor::Slice { size } => Ok(*size),
                Constructor::ConstantValue { .. } => Ok(0),
                _ => Err(incompatible_constructor()),
            },
            TyKind::Reference(_) => Ok(1),
            TyKind::Adt(adt) => match (&adt.item, self) {
                (AnyRsStructOrEnumItemElement::StructItem(item), _) => Ok(item.size(db)),
                (AnyRsStructOrEnumItemElement::EnumItem(_), Constructor::Variant { variant }) => {
                    Ok(variant.size(db))
                }
                _ => Err(incompatible_constructor()),
            },
            _ => Ok(0),
        }
    }

    pub fn covered_by_range(
        &self,
        from: &ConstExprValue,
        to: &ConstExprValue,
        included: bool,
    ) -> Result<bool, CheckMatchException> {
        match self {
            Constructor::Single => Ok(true),
            Constructor::ConstantValue { value } => {
                if compare_to(value, from)?.is_lt() {
                    return Ok(false);
                }
                let upper = compare_to(value, to)?;
                Ok(if included {
                    upper.is_le()
                } else {
                    upper.is_lt()
                })
            }
            Constructor::ConstantRange {
                start,
                end,
                include_end,
            } => {
                let end_included = if *include_end { included } else { !included };
                let end_covered = compare_to(end, to)?.is_lt() || (end_included && to == end);
                if !end_covered {
                    return Ok(false);
                }
                Ok(compare_to(start, from)?.is_ge())
            }
            Constructor::Variant { .. } | Constructor::Slice { .. } => Ok(false),
        }
    }

    pub fn sub_types(&self, db: &RoverDb, type_: &Ty) -> Result<Vec<Ty>, CheckMatchException> {
        match type_.kind() {
            TyKind::Tuple(tuple) => Ok(tuple.types.clone()),
            TyKind::Slice(_) | TyKind::Array(_) => match self {
                Constructor::Slice { size } => Ok(vec![type_.clone(); *size]),
                Constructor::ConstantValue { .. } => Ok(Vec::new()),
                _ => Err(incompatible_constructor()),
            },
            TyKind::Reference(reference) => Ok(vec![reference.referenced.clone()]),
            TyKind::Adt(adt) => match (self, &adt.item) {
                (Constructor::Single, AnyRsStructOrEnumItemElement::StructItem(item)) => {
                    let subst = type_.type_parameter_values(db);
                    Ok(item
                        .field_types(db)
                        .iter()
                        .map(|ty| ty.substitute(&subst))
                        .collect())
                }
                (Constructor::Variant { variant }, _) => {
                    let subst = type_.type_parameter_values(db);
                    Ok(variant
                        .field_types(db)
                        .iter()
                        .map(|ty| ty.substitute(&subst))
                        .collect())
                }
                _ => Ok(Vec::new()),
            },
            _ => Ok(Vec::new()),
        }
    }

    fn all_constructors_lazy(
        db: &RoverDb,
        ty: &Ty,
    ) -> Result<Box<dyn Iterator<Item = Constructor>>, CheckMatchException> {
        match ty.kind() {
            TyKind::Bool(_) => Ok(Box::new([true, false].into_iter().map(|value| {
                Constructor::ConstantValue {
                    value: ConstExprValue::Bool(value),
                }
            }))),
            TyKind::Adt(adt) => match &adt.item {
                AnyRsStructOrEnumItemElement::EnumItem(item) => Ok(Box::new(
                    item.variants(db)
                        .into_iter()
                        .map(|variant| Constructor::Variant { variant }),
                )),
                AnyRsStructOrEnumItemElement::StructItem(_) => {
                    Ok(Box::new(std::iter::once(Constructor::Single)))
                }
            },
            TyKind::Array(_) | TyKind::Slice(_) => Err(CheckMatchException::new(
                "Slice and array constructors are not supported",
            )),
            _ => Ok(Box::new(std::iter::once(Constructor::Single))),
        }
    }

    pub fn is_inhabited(db: &RoverDb, ty: &Ty) -> Result<bool, CheckMatchException> {
        Ok(Self::all_constructors_lazy(db, ty)?.next().is_some())
    }

    pub fn all_constructors(
        db: &RoverDb,
        ty: &Ty,
    ) -> Result<Vec<Constructor>, CheckMatchException> {
        Ok(Self::all_constructors_lazy(db, ty)?.collect())
    }
}

fn incompatible_constructor() -> CheckMatchException {
    CheckMatchException::new("Incompatible constructor")
}

fn compare_to(
    this: &ConstExprValue,
    other: &ConstExprValue,
) -> Result<Ordering, CheckMatchException> {
    match (this, other) {
        (ConstExprValue::Bool(a), ConstExprValue::Bool(b)) => Ok(a.cmp(b)),
        (ConstExprValue::Integer { value: a, .. }, ConstExprValue::Integer { value: b, .. }) => {
            Ok(a.cmp(b))
        }
        (ConstExprValue::Float { value: a, .. }, ConstExprValue::Float { value: b, .. }) => {
            Ok(a.total_cmp(b))
        }
        (ConstExprValue::Str { value: a, .. }, ConstExprValue::Str { value: b, .. })
        | (ConstExprValue::Char(a), ConstExprValue::Char(b)) => {
            Ok(a.encode_utf16().cmp(b.encode_utf16()))
        }
        _ => Err(CheckMatchException::new(format!(
            "Comparison of incompatible types: {} and {}",
            value_kind_name(this),
            value_kind_name(other)
        ))),
    }
}

fn value_kind_name(value: &ConstExprValue) -> &'static str {
    match value {
        ConstExprValue::Bool(_) => "Bool",
        ConstExprValue::Integer { .. } => "Integer",
        ConstExprValue::Float { .. } => "Float",
        ConstExprValue::Char(_) => "Char",
        ConstExprValue::Str { .. } => "Str",
    }
}
