//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsUseGroup.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsUseGroup, RsUseSpeck};

use crate::psi::element::PsiNode;

pub trait RsUseGroupExt {
    /// The use speck the group belongs to.
    fn parent_use_speck(&self, db: &RoverDb) -> PsiNode<RsUseSpeck>;

    /// The only speck of a group that can be written without braces: not `{self}` and
    /// without comments.
    fn as_trivial(&self, db: &RoverDb) -> Option<PsiNode<RsUseSpeck>>;
}

impl RsUseGroupExt for PsiNode<RsUseGroup> {
    fn parent_use_speck(&self, db: &RoverDb) -> PsiNode<RsUseSpeck> {
        self.parent(db)
            .and_then(|parent| parent.cast())
            .expect("invariant: a use group is a child of a use speck")
    }

    fn as_trivial(&self, db: &RoverDb) -> Option<PsiNode<RsUseSpeck>> {
        todo!()
    }
}
