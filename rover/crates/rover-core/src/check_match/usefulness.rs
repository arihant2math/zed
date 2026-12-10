//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/Usefulness.kt

use std::fmt;

use rover_db::RoverDb;

use crate::check_match::check_match_utils::{CheckMatchException, CheckMatchUtilsMatrixExt};
use crate::check_match::constructor::Constructor;
use crate::check_match::pattern::Pattern;
use crate::check_match::pattern_kind::{PatternKind, SliceField};
use crate::psi::element::AnyRsMod;
use crate::psi::ext::rs_doc_and_attribute_owner::RsDocAndAttributeOwnerExt;
use crate::psi::ext::rs_element::RsElementExt;
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyKind};

/// A witness of non-exhaustiveness.
/// At the end of exhaustiveness checking, the witness will have length 1,
/// but in the middle of the algorithm, it can contain multiple patterns.
#[derive(Debug, Clone, Default)]
pub struct Witness {
    pub patterns: Vec<Pattern>,
}

impl Witness {
    pub fn new(patterns: Vec<Pattern>) -> Witness {
        Witness { patterns }
    }

    pub fn push_wild_constructor(
        mut self,
        db: &RoverDb,
        constructor: &Constructor,
        type_: &Ty,
    ) -> Result<Witness, CheckMatchException> {
        for ty in constructor.sub_types(db, type_)? {
            self.patterns.push(Pattern::wild(ty));
        }
        self.apply_constructor(db, constructor, type_)
    }

    pub fn apply_constructor(
        mut self,
        db: &RoverDb,
        constructor: &Constructor,
        type_: &Ty,
    ) -> Result<Witness, CheckMatchException> {
        let arity = constructor.arity(db, type_)?;
        let len = self.patterns.len();
        if arity > len {
            return Err(CheckMatchException::new(
                "Witness has fewer patterns than the constructor arity",
            ));
        }
        let mut pats = self.patterns.split_off(len - arity);
        pats.reverse();
        let kind = match type_.kind() {
            TyKind::Adt(adt) => match &adt.item {
                AnyRsStructOrEnumItemElement::EnumItem(item) => {
                    let Constructor::Variant { variant } = constructor else {
                        return Err(CheckMatchException::new(
                            "Enum type requires a variant constructor",
                        ));
                    };
                    PatternKind::Variant {
                        item: item.clone(),
                        variant: variant.clone(),
                        sub_patterns: pats,
                    }
                }
                AnyRsStructOrEnumItemElement::StructItem(_) => {
                    PatternKind::Leaf { sub_patterns: pats }
                }
            },
            TyKind::Tuple(_) => PatternKind::Leaf { sub_patterns: pats },
            TyKind::Reference(_) => match pats.into_iter().next() {
                Some(sub_pattern) => PatternKind::Deref {
                    sub_pattern: Box::new(sub_pattern),
                },
                None => {
                    return Err(CheckMatchException::new(
                        "Reference constructor without a sub pattern",
                    ));
                }
            },
            TyKind::Slice(_) | TyKind::Array(_) => {
                return Err(CheckMatchException::new(
                    "Slice and array witnesses are not supported",
                ));
            }
            _ => match constructor {
                Constructor::ConstantValue { value } => PatternKind::Const {
                    value: value.clone(),
                },
                _ => PatternKind::Wild,
            },
        };
        self.patterns.push(Pattern::new(type_.clone(), kind));
        Ok(self)
    }
}

impl fmt::Display for Witness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.patterns)
    }
}

#[derive(Debug, Clone)]
pub enum Usefulness {
    UsefulWithWitness { witnesses: Vec<Witness> },
    Useful,
    Useless,
}

impl Usefulness {
    pub fn useful_with_witness_empty() -> Usefulness {
        Usefulness::UsefulWithWitness {
            witnesses: vec![Witness::default()],
        }
    }

    pub fn is_useful(&self) -> bool {
        !matches!(self, Usefulness::Useless)
    }
}

/// See the detailed description in
/// [rustc's `_match.rs`](https://github.com/rust-lang/rust/blob/dfe1e3b641abbede6230e3931d14f0d43e5b8e54/src/librustc_mir_build/thir/pattern/_match.rs).
///
/// The original algorithm is from [INRIA](https://moscova.inria.fr/~maranget/papers/warn/warn004.html).
pub fn is_useful(
    db: &RoverDb,
    matrix: &[Vec<Pattern>],
    patterns: &[Pattern],
    with_witness: bool,
    crate_root: Option<&AnyRsMod>,
    is_top_level: bool,
) -> Result<Usefulness, CheckMatchException> {
    let expand_constructors =
        |constructors: &[Constructor], type_: &Ty| -> Result<Usefulness, CheckMatchException> {
            let results = constructors
                .iter()
                .map(|constructor| {
                    is_useful_specialized(
                        db,
                        matrix,
                        patterns,
                        constructor,
                        type_,
                        with_witness,
                        crate_root,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(results
                .into_iter()
                .find(Usefulness::is_useful)
                .unwrap_or(Usefulness::Useless))
        };

    let Some(pattern) = patterns.first() else {
        return Ok(if !matrix.is_empty() {
            Usefulness::Useless
        } else if with_witness {
            Usefulness::useful_with_witness_empty()
        } else {
            Usefulness::Useful
        });
    };

    let type_ = match matrix.first_column_type()? {
        Some(ty) => ty,
        None => pattern.ergonomic_type(),
    };

    // Integer and `char` ranges are split at the borders of the ranges in the first column of
    // `matrix`, so that each of them is either covered by a row or disjoint from it.
    let int_ranges = Constructor::all_int_ranges(&type_);

    // If `pattern` is a constructor pattern, then its usefulness can be reduced to whether it is
    // useful when we ignore all the patterns in the first column of `matrix` that involve other
    // constructors.
    if let Some(constructors) = pattern.constructors()? {
        let constructors = if int_ranges.is_some() {
            Constructor::split_int_ranges(constructors, &first_column_constructors(matrix)?, &type_)
        } else {
            constructors
        };
        return expand_constructors(&constructors, &type_);
    }

    // Otherwise, `pattern` is a wildcard (or a binding, which is basically the same).
    // We look at the list of constructors that appear in the first column of `matrix`.
    let used_constructors = first_column_constructors(matrix)?;
    let is_int_range = int_ranges.is_some();
    let all_constructors = match int_ranges {
        Some(ranges) => Constructor::split_int_ranges(ranges, &used_constructors, &type_),
        None => Constructor::all_constructors(db, &type_)?,
    };
    let missing_constructors: Vec<Constructor> = all_constructors
        .iter()
        .filter(|constructor| {
            !used_constructors
                .iter()
                .any(|used| constructor.is_covered_by(used))
        })
        .cloned()
        .collect();

    let is_privately_empty = all_constructors.is_empty();
    let adt_item = match type_.kind() {
        TyKind::Adt(adt) => Some(&adt.item),
        _ => None,
    };
    let is_declared_non_exhaustive = adt_item.is_some_and(|item| {
        item.query_attributes(db)
            .has_atom_attribute(db, "non_exhaustive")
    });
    let is_in_different_crate =
        adt_item.is_some_and(|item| item.crate_root(db).as_ref() != crate_root);

    let is_non_exhaustive =
        is_privately_empty || (is_declared_non_exhaustive && is_in_different_crate);

    if missing_constructors.is_empty() && !is_non_exhaustive {
        // If all possible constructors are present, we must check whether the wildcard `pattern`
        // covers any unmatched value. The wildcard pattern is useful in this case if it is useful
        // when specialized to one of the possible constructors.
        return expand_constructors(&all_constructors, &type_);
    }

    // If there are `missing_constructors`, then our wildcard `pattern` might be useful.
    // But `missing_constructors` can be matched by wildcards in the beginning of rows, so we need
    // to check usefulness of the remaining patterns in a submatrix containing all rows starting
    // with a wildcard.
    let wildcard_submatrix: Vec<Vec<Pattern>> = matrix
        .iter()
        .filter(|row| {
            matches!(
                row.first().map(|pattern| &pattern.kind),
                Some(PatternKind::Wild | PatternKind::Binding { .. })
            )
        })
        .map(|row| row[1..].to_vec())
        .collect();
    let remaining_patterns = &patterns[1..];

    let result = is_useful(
        db,
        &wildcard_submatrix,
        remaining_patterns,
        with_witness,
        crate_root,
        false,
    )?;

    let Usefulness::UsefulWithWitness { witnesses } = result else {
        return Ok(result);
    };

    let report_constructors = is_top_level && !type_.is_integral();
    let new_witnesses = if is_int_range
        || (!report_constructors && (is_non_exhaustive || used_constructors.is_empty()))
    {
        witnesses
            .into_iter()
            .map(|mut witness| {
                witness.patterns.push(Pattern::wild(type_.clone()));
                witness
            })
            .collect()
    } else {
        let mut new_witnesses = Vec::new();
        for witness in witnesses {
            for constructor in &missing_constructors {
                new_witnesses.push(witness.clone().push_wild_constructor(
                    db,
                    constructor,
                    &type_,
                )?);
            }
        }
        new_witnesses
    };
    Ok(Usefulness::UsefulWithWitness {
        witnesses: new_witnesses,
    })
}

fn first_column_constructors(
    matrix: &[Vec<Pattern>],
) -> Result<Vec<Constructor>, CheckMatchException> {
    let mut constructors = Vec::new();
    for pattern in matrix.first_column() {
        constructors.extend(pattern.constructors()?.unwrap_or_default());
    }
    Ok(constructors)
}

fn is_useful_specialized(
    db: &RoverDb,
    matrix: &[Vec<Pattern>],
    patterns: &[Pattern],
    constructor: &Constructor,
    type_: &Ty,
    with_witness: bool,
    crate_root: Option<&AnyRsMod>,
) -> Result<Usefulness, CheckMatchException> {
    let Some(new_patterns) = specialize_row(db, patterns, constructor, type_)? else {
        return Ok(Usefulness::Useless);
    };
    let mut new_matrix = Vec::new();
    for row in matrix {
        if let Some(row) = specialize_row(db, row, constructor, type_)? {
            new_matrix.push(row);
        }
    }

    match is_useful(
        db,
        &new_matrix,
        &new_patterns,
        with_witness,
        crate_root,
        false,
    )? {
        Usefulness::UsefulWithWitness { witnesses } => Ok(Usefulness::UsefulWithWitness {
            witnesses: witnesses
                .into_iter()
                .map(|witness| witness.apply_constructor(db, constructor, type_))
                .collect::<Result<_, _>>()?,
        }),
        useful => Ok(useful),
    }
}

fn specialize_row(
    db: &RoverDb,
    row: &[Pattern],
    constructor: &Constructor,
    type_: &Ty,
) -> Result<Option<Vec<Pattern>>, CheckMatchException> {
    let Some(first_pattern) = row.first() else {
        return Ok(Some(Vec::new()));
    };
    let mut wild_patterns: Vec<Pattern> = constructor
        .sub_types(db, type_)?
        .into_iter()
        .map(Pattern::wild)
        .collect();

    let head = match &first_pattern.kind {
        PatternKind::Variant { sub_patterns, .. } => {
            let first_constructor = first_pattern
                .constructors()?
                .and_then(|constructors| constructors.into_iter().next());
            if first_constructor.as_ref() == Some(constructor) {
                fill_with_sub_patterns(&mut wild_patterns, sub_patterns);
                Some(wild_patterns)
            } else {
                None
            }
        }

        PatternKind::Leaf { sub_patterns } => {
            fill_with_sub_patterns(&mut wild_patterns, sub_patterns);
            Some(wild_patterns)
        }

        PatternKind::Deref { sub_pattern } => Some(vec![(**sub_pattern).clone()]),

        PatternKind::Const { value } => {
            if matches!(constructor, Constructor::Slice { .. }) {
                return Err(CheckMatchException::new(
                    "Constant patterns against slices are not supported",
                ));
            }
            constructor
                .covered_by_range(value, value, true)?
                .then(Vec::new)
        }

        PatternKind::Range {
            lc,
            rc,
            is_inclusive,
        } => constructor
            .covered_by_range(lc, rc, *is_inclusive)?
            .then(Vec::new),

        PatternKind::Slice(SliceField { .. }) | PatternKind::Array(SliceField { .. }) => {
            return Err(CheckMatchException::new(
                "Slice and array patterns are not supported",
            ));
        }

        PatternKind::Wild | PatternKind::Binding { .. } => Some(wild_patterns),
    };

    Ok(head.map(|mut head| {
        head.extend_from_slice(&row[1..]);
        head
    }))
}

fn fill_with_sub_patterns(patterns: &mut Vec<Pattern>, sub_patterns: &[Pattern]) {
    for (index, pattern) in sub_patterns.iter().enumerate() {
        while patterns.len() <= index {
            patterns.push(Pattern::wild(Ty::unknown()));
        }
        patterns[index] = pattern.clone();
    }
}
