//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPolybound.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPolybound;

use crate::psi::element::PsiNode;
use crate::psi::ext::PsiElementPsiNodeExt;

pub trait RsPolyboundExt {
    /// `?Sized`
    fn has_q(&self, db: &RoverDb) -> bool;

    /// `~const Trait`
    fn has_const(&self, db: &RoverDb) -> bool;
}

impl RsPolyboundExt for PsiNode<RsPolybound> {
    fn has_q(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.has_q,
            None => self.syntax_node(db).q().is_some(),
        }
    }

    fn has_const(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.has_const,
            None => self.syntax_node(db).tilde_const().is_some(),
        }
    }
}
