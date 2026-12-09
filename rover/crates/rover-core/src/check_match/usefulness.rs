//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/Usefulness.kt

use std::fmt;

use rover_db::RoverDb;

use crate::check_match::check_match_utils::CheckMatchException;
use crate::check_match::constructor::Constructor;
use crate::check_match::pattern::Pattern;
use crate::psi::element::AnyRsMod;
use crate::types::ty::ty::Ty;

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
        self,
        db: &RoverDb,
        constructor: &Constructor,
        type_: &Ty,
    ) -> Result<Witness, CheckMatchException> {
        todo!()
    }

    pub fn apply_constructor(
        self,
        db: &RoverDb,
        constructor: &Constructor,
        type_: &Ty,
    ) -> Result<Witness, CheckMatchException> {
        todo!()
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
    todo!()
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
    todo!()
}

fn specialize_row(
    db: &RoverDb,
    row: &[Pattern],
    constructor: &Constructor,
    type_: &Ty,
) -> Result<Option<Vec<Pattern>>, CheckMatchException> {
    todo!()
}

fn fill_with_sub_patterns(patterns: &mut Vec<Pattern>, sub_patterns: &[Pattern]) {
    for (index, pattern) in sub_patterns.iter().enumerate() {
        while patterns.len() <= index {
            patterns.push(Pattern::wild(Ty::unknown()));
        }
        patterns[index] = pattern.clone();
    }
}
