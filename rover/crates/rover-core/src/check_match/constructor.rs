//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/Constructor.kt

use std::cmp::Ordering;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsEnumVariant;

use crate::check_match::check_match_utils::CheckMatchException;
use crate::psi::element::PsiNode;
use crate::types::consts::const_::ConstExprValue;
use crate::types::ty::ty::Ty;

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
        todo!()
    }

    pub fn covered_by_range(
        &self,
        from: &ConstExprValue,
        to: &ConstExprValue,
        included: bool,
    ) -> Result<bool, CheckMatchException> {
        todo!()
    }

    pub fn sub_types(&self, db: &RoverDb, type_: &Ty) -> Result<Vec<Ty>, CheckMatchException> {
        todo!()
    }

    fn all_constructors_lazy(
        db: &RoverDb,
        ty: &Ty,
    ) -> Result<Box<dyn Iterator<Item = Constructor>>, CheckMatchException> {
        todo!()
    }

    pub fn is_inhabited(db: &RoverDb, ty: &Ty) -> Result<bool, CheckMatchException> {
        todo!()
    }

    pub fn all_constructors(
        db: &RoverDb,
        ty: &Ty,
    ) -> Result<Vec<Constructor>, CheckMatchException> {
        todo!()
    }
}

fn compare_to(
    this: &ConstExprValue,
    other: &ConstExprValue,
) -> Result<Ordering, CheckMatchException> {
    todo!()
}
