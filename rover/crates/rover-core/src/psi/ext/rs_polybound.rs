//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPolybound.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPolybound;

use crate::psi::element::PsiNode;
use crate::psi::ext::{PsiElementPsiNodeExt, RsReferenceElementBase};

pub trait RsPolyboundExt {
    /// `?Sized`
    fn has_q(&self, db: &RoverDb) -> bool;

    /// `~const Trait`
    fn has_const(&self, db: &RoverDb) -> bool;

    /// Whether the bound removes the implicit `Sized` bound of a type parameter: `?Sized`, or
    /// one of the weaker sizedness traits `PointeeSized` and `MetaSized` that recent standard
    /// libraries use instead of `?Sized`.
    fn relaxes_sized(&self, db: &RoverDb) -> bool;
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

    fn relaxes_sized(&self, db: &RoverDb) -> bool {
        if self.has_q(db) {
            return true;
        }
        let name = self
            .bound(db)
            .and_then(|bound| bound.trait_ref(db))
            .and_then(|trait_ref| trait_ref.path(db))
            .and_then(|path| RsReferenceElementBase::reference_name(&path, db));
        matches!(name.as_deref(), Some("PointeeSized" | "MetaSized"))
    }
}
