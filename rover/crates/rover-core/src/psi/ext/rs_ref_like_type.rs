//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsRefLikeType.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsRefLikeType;

use crate::psi::element::PsiNode;
use crate::psi::ext::PsiElementPsiNodeExt;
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
        Mutability::value_of(match self.green_stub(db) {
            Some(stub) => stub.is_mut,
            None => self.syntax_node(db).mut_().is_some(),
        })
    }

    fn is_ref(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_ref,
            None => self.syntax_node(db).and().is_some(),
        }
    }

    fn is_pointer(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_pointer,
            None => self.syntax_node(db).mul().is_some(),
        }
    }
}
