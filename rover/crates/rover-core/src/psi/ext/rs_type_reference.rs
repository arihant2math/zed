//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeReference.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeReference;

use crate::psi::element::PsiNode;

pub trait RsTypeReferenceExt {
    /// The type inside any number of parentheses.
    fn skip_parens(&self, db: &RoverDb) -> PsiNode<RsTypeReference>;

    /// The outermost type reference this one is nested in through paths, tuples and
    /// references.
    fn owner(&self, db: &RoverDb) -> PsiNode<RsTypeReference>;
}

impl RsTypeReferenceExt for PsiNode<RsTypeReference> {
    fn skip_parens(&self, db: &RoverDb) -> PsiNode<RsTypeReference> {
        todo!()
    }

    fn owner(&self, db: &RoverDb) -> PsiNode<RsTypeReference> {
        todo!()
    }
}
