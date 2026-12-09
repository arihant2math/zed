//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitRef.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsTraitItem, RsTraitRef};

use crate::psi::element::PsiNode;
use crate::psi::ext::RsReferenceElement;
use crate::types::BoundElement;

pub trait RsTraitRefExt {
    fn resolve_to_trait(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>>;

    /// The trait with the generic arguments of the reference.
    fn resolve_to_bound_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>>;

    /// Whether the reference uses the parenthesized `Fn(A) -> B` syntax.
    fn parenthesized(&self, db: &RoverDb) -> bool;
}

impl RsTraitRefExt for PsiNode<RsTraitRef> {
    fn resolve_to_trait(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.path(db)?
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsTraitItem>>()
    }

    fn resolve_to_bound_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        self.path(db)?
            .reference(db)?
            .advanced_resolve(db)?
            .downcast()
    }

    fn parenthesized(&self, db: &RoverDb) -> bool {
        self.path(db)
            .is_some_and(|path| path.value_parameter_list(db).is_some())
    }
}
