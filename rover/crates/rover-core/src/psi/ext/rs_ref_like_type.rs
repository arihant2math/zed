//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsRefLikeType.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsRefLikeType;

use crate::psi::element::PsiNode;
use crate::types::ty::Mutability;

pub trait RsRefLikeTypeExt {
    fn mutability(&self, db: &RoverDb) -> Mutability;

    /// `&T`
    fn is_ref(&self, db: &RoverDb) -> bool;

    /// `*const T` or `*mut T`
    fn is_pointer(&self, db: &RoverDb) -> bool;
}

impl RsRefLikeTypeExt for PsiNode<RsRefLikeType> {
    fn mutability(&self, db: &RoverDb) -> Mutability {
        todo!()
    }

    fn is_ref(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_pointer(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
