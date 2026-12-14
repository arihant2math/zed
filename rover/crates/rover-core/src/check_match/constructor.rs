//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/Constructor.kt

use std::cmp::Ordering;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsEnumVariant;

use crate::check_match::check_match_utils::CheckMatchException;
use crate::psi::element::PsiNode;
use crate::psi::ext::{RsDocAndAttributeOwnerExt, RsEnumItemExt, RsFieldsOwnerExt};
use crate::types::consts::const_::ConstExprValue;
use crate::types::infer::fold::FoldExt;
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyInteger, TyKind};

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

    /// Whether every value matched by `self` is matched by `other`.
    pub fn is_covered_by(&self, other: &Constructor) -> bool {
        match (
            IntRange::of_constructor(self),
            IntRange::of_constructor(other),
        ) {
            (Some(this), Some(other)) => this.is_subrange_of(other),
            _ => self == other,
        }
    }

    /// Splits the integer and `char` ranges among `constructors` at the borders of the ranges of
    /// `column`, so that each resulting range is either fully covered by or disjoint from every
    /// constructor of `column`. Other constructors are kept unchanged.
    pub fn split_int_ranges(
        constructors: Vec<Constructor>,
        column: &[Constructor],
        type_: &Ty,
    ) -> Vec<Constructor> {
        if IntRange::domain(type_).is_none() {
            return constructors;
        }
        let mut borders: Vec<i128> = column
            .iter()
            .filter_map(IntRange::of_constructor)
            .flat_map(|range| [range.lo, range.hi + 1])
            .collect();
        borders.sort_unstable();
        borders.dedup();
        constructors
            .into_iter()
            .flat_map(|constructor| match IntRange::of_constructor(&constructor) {
                Some(range) => range
                    .split(&borders)
                    .map(|range| range.to_constructor(type_))
                    .collect(),
                None => vec![constructor],
            })
            .collect()
    }

    /// The constructors of all values of an integer or `char` type whose values can be
    /// enumerated by ranges, `None` for other types.
    pub fn all_int_ranges(type_: &Ty) -> Option<Vec<Constructor>> {
        let domain = IntRange::domain(type_)?;
        Some(
            domain
                .iter()
                .map(|range| range.to_constructor(type_))
                .collect(),
        )
    }

    /// The smallest and the largest values of an integer or `char` type whose values can be
    /// enumerated by ranges.
    pub fn int_bounds(type_: &Ty) -> Option<(ConstExprValue, ConstExprValue)> {
        let domain = IntRange::domain(type_)?;
        let min = domain.first()?.lo;
        let max = domain.last()?.hi;
        Some((
            IntRange::to_value(min, type_),
            IntRange::to_value(max, type_),
        ))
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
                AnyRsStructOrEnumItemElement::EnumItem(item) => {
                    let mut variants = item.variants(db);
                    variants.retain(|variant| variant.exists_after_expansion_self(db));
                    Ok(Box::new(
                        variants
                            .into_iter()
                            .map(|variant| Constructor::Variant { variant }),
                    ))
                }
                AnyRsStructOrEnumItemElement::StructItem(_) => {
                    Ok(Box::new(std::iter::once(Constructor::Single)))
                }
            },
            TyKind::Never => Ok(Box::new(std::iter::empty())),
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
        (ConstExprValue::Str { value: a, .. }, ConstExprValue::Str { value: b, .. }) => {
            Ok(a.encode_utf16().cmp(b.encode_utf16()))
        }
        (ConstExprValue::Char(a), ConstExprValue::Char(b)) => Ok(a.chars().cmp(b.chars())),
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

/// A non-empty inclusive range of integer or `char` values, the latter as code points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IntRange {
    lo: i128,
    hi: i128,
}

impl IntRange {
    /// The values of `type_` as ranges, for integer types whose values are exactly representable
    /// by [`ConstExprValue::Integer`] and for `char`.
    fn domain(type_: &Ty) -> Option<&'static [IntRange]> {
        const fn range(lo: i128, hi: i128) -> IntRange {
            IntRange { lo, hi }
        }
        const fn signed(bits: u32) -> [IntRange; 1] {
            [range(-(1 << (bits - 1)), (1 << (bits - 1)) - 1)]
        }
        const fn unsigned(bits: u32) -> [IntRange; 1] {
            [range(0, (1 << bits) - 1)]
        }
        static U8: [IntRange; 1] = unsigned(8);
        static U16: [IntRange; 1] = unsigned(16);
        static U32: [IntRange; 1] = unsigned(32);
        static I8: [IntRange; 1] = signed(8);
        static I16: [IntRange; 1] = signed(16);
        static I32: [IntRange; 1] = signed(32);
        static I64: [IntRange; 1] = signed(64);
        static CHAR: [IntRange; 2] = [range(0, 0xD7FF), range(0xE000, 0x10FFFF)];
        match type_.kind() {
            TyKind::Integer(integer, _) => match integer {
                TyInteger::U8 => Some(&U8),
                TyInteger::U16 => Some(&U16),
                TyInteger::U32 => Some(&U32),
                TyInteger::I8 => Some(&I8),
                TyInteger::I16 => Some(&I16),
                TyInteger::I32 => Some(&I32),
                TyInteger::I64 | TyInteger::ISize => Some(&I64),
                TyInteger::U64 | TyInteger::U128 | TyInteger::USize | TyInteger::I128 => None,
            },
            TyKind::Char(_) => Some(&CHAR),
            _ => None,
        }
    }

    fn value(value: &ConstExprValue) -> Option<i128> {
        match value {
            ConstExprValue::Integer { value, .. } => Some(i128::from(*value)),
            ConstExprValue::Char(value) => {
                let mut chars = value.chars();
                let char = chars.next()?;
                chars
                    .next()
                    .is_none()
                    .then_some(i128::from(u32::from(char)))
            }
            _ => None,
        }
    }

    fn of_constructor(constructor: &Constructor) -> Option<IntRange> {
        match constructor {
            Constructor::ConstantValue { value } => {
                let value = Self::value(value)?;
                Some(IntRange {
                    lo: value,
                    hi: value,
                })
            }
            Constructor::ConstantRange {
                start,
                end,
                include_end,
            } => {
                let lo = Self::value(start)?;
                let end = Self::value(end)?;
                let hi = if *include_end { end } else { end - 1 };
                (lo <= hi).then_some(IntRange { lo, hi })
            }
            _ => None,
        }
    }

    fn is_subrange_of(self, other: IntRange) -> bool {
        other.lo <= self.lo && self.hi <= other.hi
    }

    /// Splits `self` before each of the sorted `borders` inside it.
    fn split(self, borders: &[i128]) -> impl Iterator<Item = IntRange> + '_ {
        let mut lo = self.lo;
        borders
            .iter()
            .copied()
            .filter(move |&border| self.lo < border && border <= self.hi)
            .chain(std::iter::once(self.hi + 1))
            .map(move |next| {
                let range = IntRange { lo, hi: next - 1 };
                lo = next;
                range
            })
    }

    fn to_value(value: i128, type_: &Ty) -> ConstExprValue {
        match type_.kind() {
            TyKind::Char(_) => {
                let char = u32::try_from(value)
                    .ok()
                    .and_then(char::from_u32)
                    .unwrap_or(char::REPLACEMENT_CHARACTER);
                ConstExprValue::Char(char.to_string())
            }
            _ => ConstExprValue::Integer {
                value: i64::try_from(value).unwrap_or(i64::MAX),
                expected_ty: type_.clone(),
            },
        }
    }

    fn to_constructor(self, type_: &Ty) -> Constructor {
        if self.lo == self.hi {
            Constructor::ConstantValue {
                value: Self::to_value(self.lo, type_),
            }
        } else {
            Constructor::ConstantRange {
                start: Self::to_value(self.lo, type_),
                end: Self::to_value(self.hi, type_),
                include_end: true,
            }
        }
    }
}
