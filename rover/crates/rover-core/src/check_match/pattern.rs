//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/Pattern.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFieldsOwner;

use crate::check_match::check_match_utils::CheckMatchException;
use crate::check_match::constructor::Constructor;
use crate::check_match::pattern_kind::PatternKind;
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyKind};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pattern {
    pub ty: Ty,
    pub kind: PatternKind,
}

impl Pattern {
    pub fn new(ty: Ty, kind: PatternKind) -> Pattern {
        Pattern { ty, kind }
    }

    pub fn wild(ty: Ty) -> Pattern {
        Pattern::new(ty, PatternKind::Wild)
    }

    pub fn text(&self, db: &RoverDb, ctx: Option<&AnyRsElement>) -> String {
        todo!()
    }

    pub fn constructors(&self) -> Result<Option<Vec<Constructor>>, CheckMatchException> {
        todo!()
    }

    /// The type of the pattern suitable for generating constructors: the dereferenced [`Self::ty`]
    /// when it is a (multi)reference to an enum, [`Self::ty`] otherwise.
    pub fn ergonomic_type(&self) -> Ty {
        let mut referenced_base = &self.ty;
        while let TyKind::Reference(reference) = referenced_base.kind() {
            referenced_base = &reference.referenced;
        }
        match referenced_base.kind() {
            TyKind::Adt(adt) if matches!(adt.item, AnyRsStructOrEnumItemElement::EnumItem(_)) => {
                referenced_base.clone()
            }
            _ => self.ty.clone(),
        }
    }
}

fn initializer<N: RsFieldsOwner>(
    db: &RoverDb,
    owner: &PsiNode<N>,
    sub_patterns: &[Pattern],
    ctx: Option<&AnyRsElement>,
) -> String {
    todo!()
}
